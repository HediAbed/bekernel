use std::env;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use build_record::ImageCacheSettings;

use crate::XtaskError;

const HOME_VARIABLE: &str = "HOME";
const HOME_PREFIX: &str = "~/";
const STAGING_EXTENSION: &str = "partial";
const BYTES_PER_GIB: u64 = 1024 * 1024 * 1024;
const DISK_BLOCK_BYTES: u64 = 512;
const STALE_STAGING_AGE: Duration = Duration::from_hours(24);
const LAYER_EXTENSION: &str = "erofs";

#[derive(Debug)]
pub struct StateCache {
    directory: PathBuf,
    limit_bytes: u64,
}

#[derive(Debug)]
struct Entry {
    path: PathBuf,
    bytes: u64,
    modified: SystemTime,
}

fn resolve_directory(setting: &str, home: Option<PathBuf>) -> Result<PathBuf, XtaskError> {
    match setting.strip_prefix(HOME_PREFIX) {
        Some(below_home) => Ok(home.ok_or(XtaskError::NoHomeDirectory)?.join(below_home)),
        None => Ok(PathBuf::from(setting)),
    }
}

fn evictions(mut entries: Vec<Entry>, limit_bytes: u64) -> Vec<PathBuf> {
    entries.sort_by_key(|entry| entry.modified);
    let mut total: u64 = entries.iter().map(|entry| entry.bytes).sum();
    let keep_newest = entries.len().saturating_sub(1);
    let mut evicted = Vec::new();
    for entry in entries.iter().take(keep_newest) {
        if total <= limit_bytes {
            break;
        }
        total -= entry.bytes;
        evicted.push(entry.path.clone());
    }
    evicted
}

fn entry_of(path: PathBuf) -> Result<Entry, XtaskError> {
    let metadata = fs::metadata(&path).map_err(XtaskError::io(&path))?;
    let modified = metadata.modified().map_err(XtaskError::io(&path))?;
    Ok(Entry { bytes: metadata.blocks() * DISK_BLOCK_BYTES, path, modified })
}

fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension().is_some_and(|found| found == extension)
}

impl StateCache {
    pub fn open(settings: &ImageCacheSettings) -> Result<Self, XtaskError> {
        let home = env::var_os(HOME_VARIABLE).map(PathBuf::from);
        let directory = resolve_directory(&settings.directory, home)?;
        Ok(Self { directory, limit_bytes: settings.limit_gib * BYTES_PER_GIB })
    }

    pub fn directory(&self) -> &Path {
        &self.directory
    }

    fn files_with(&self, extension: &str) -> Result<Vec<PathBuf>, XtaskError> {
        let listing = fs::read_dir(&self.directory).map_err(XtaskError::io(&self.directory))?;
        let mut found = Vec::new();
        for item in listing {
            let path = item.map_err(XtaskError::io(&self.directory))?.path();
            if has_extension(&path, extension) {
                found.push(path);
            }
        }
        Ok(found)
    }

    fn remove_stale_staging(&self) -> Result<(), XtaskError> {
        for path in self.files_with(STAGING_EXTENSION)? {
            let entry = entry_of(path)?;
            if entry.modified.elapsed().is_ok_and(|age| age > STALE_STAGING_AGE) {
                fs::remove_file(&entry.path).map_err(XtaskError::io(&entry.path))?;
            }
        }
        Ok(())
    }

    pub fn evict(&self) -> Result<Vec<PathBuf>, XtaskError> {
        self.remove_stale_staging()?;
        let mut entries = Vec::new();
        for path in self.files_with(LAYER_EXTENSION)? {
            entries.push(entry_of(path)?);
        }
        let evicted = evictions(entries, self.limit_bytes);
        for path in &evicted {
            fs::remove_file(path).map_err(XtaskError::io(path))?;
        }
        Ok(evicted)
    }

    pub fn prepare(&self) -> Result<(), XtaskError> {
        fs::create_dir_all(&self.directory).map_err(XtaskError::io(&self.directory))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_the_home_prefix_and_keeps_absolute_directories() {
        let home = Some(PathBuf::from("/home/someone"));
        assert_eq!(
            resolve_directory("~/.cache/bekernel", home.clone()).unwrap(),
            Path::new("/home/someone/.cache/bekernel")
        );
        assert_eq!(resolve_directory("/var/cache/bekernel", home).unwrap(), Path::new("/var/cache/bekernel"));
        assert!(matches!(resolve_directory("~/.cache/bekernel", None), Err(XtaskError::NoHomeDirectory)));
    }

    fn entry(name: &str, bytes: u64, age_seconds: u64) -> Entry {
        Entry {
            path: PathBuf::from(name),
            bytes,
            modified: SystemTime::UNIX_EPOCH + Duration::from_secs(age_seconds),
        }
    }

    #[test]
    fn evicts_the_oldest_entries_until_the_cache_fits() {
        let entries = vec![entry("newest", 40, 30), entry("oldest", 40, 10), entry("middle", 40, 20)];
        assert_eq!(evictions(entries, 80), vec![PathBuf::from("oldest")]);
        let entries = vec![entry("newest", 40, 30), entry("oldest", 40, 10), entry("middle", 40, 20)];
        assert_eq!(evictions(entries, 40), vec![PathBuf::from("oldest"), PathBuf::from("middle")]);
    }

    #[test]
    fn never_evicts_the_newest_entry_even_when_it_alone_exceeds_the_limit() {
        assert_eq!(evictions(vec![entry("only", 100, 1)], 10), Vec::<PathBuf>::new());
        assert_eq!(evictions(vec![entry("a", 100, 1), entry("b", 100, 2)], 10), vec![PathBuf::from("a")]);
        assert_eq!(evictions(Vec::new(), 0), Vec::<PathBuf>::new());
    }
}
