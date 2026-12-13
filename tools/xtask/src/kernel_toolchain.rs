use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use build_record::sha256_hex;

use crate::image_cache::StateCache;
use crate::{XtaskError, files, inputs};

const ENTRY_PREFIX: &str = "kernel-toolchain-";
const KEY_LENGTH: usize = 16;
const USED_MARKER: &str = "used";
const STALE_AFTER: Duration = Duration::from_hours(24 * 30);
const RECIPE_FILES: [&str; 2] = ["kernel/build/Dockerfile", "kernel/build/toolchain.sh"];
const LINKER_PATCHES: &str = "kernel/linker";

fn recipe_files(root: &Path) -> Result<Vec<PathBuf>, XtaskError> {
    let patches = files::files_below(&root.join(LINKER_PATCHES))?;
    let relative = |file: PathBuf| file.strip_prefix(root).map_or(file.clone(), Path::to_path_buf);
    Ok(RECIPE_FILES.iter().map(PathBuf::from).chain(patches.into_iter().map(relative)).collect())
}

pub fn key(root: &Path) -> Result<String, XtaskError> {
    let manifest = inputs::manifest_sha256(root, &recipe_files(root)?)?;
    Ok(sha256_hex(manifest.as_str().as_bytes())[..KEY_LENGTH].to_owned())
}

pub fn entry(cache: &StateCache, key: &str) -> PathBuf {
    cache.directory().join(format!("{ENTRY_PREFIX}{key}"))
}

fn is_entry(path: &Path) -> bool {
    path.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.starts_with(ENTRY_PREFIX))
}

fn stale(used: Option<SystemTime>, now: SystemTime) -> bool {
    used.is_none_or(|used| now.duration_since(used).is_ok_and(|age| age > STALE_AFTER))
}

fn mark_used(directory: &Path) -> Result<(), XtaskError> {
    let marker = directory.join(USED_MARKER);
    fs::write(&marker, []).map_err(XtaskError::io(&marker))
}

fn last_used(directory: &Path) -> Option<SystemTime> {
    fs::metadata(directory.join(USED_MARKER)).and_then(|marker| marker.modified()).ok()
}

pub fn prepare(cache: &StateCache, key: &str) -> Result<PathBuf, XtaskError> {
    cache.prepare()?;
    let current = entry(cache, key);
    let listing = fs::read_dir(cache.directory()).map_err(XtaskError::io(cache.directory()))?;
    for item in listing {
        let path = item.map_err(XtaskError::io(cache.directory()))?.path();
        if path != current && is_entry(&path) && path.is_dir() && stale(last_used(&path), SystemTime::now()) {
            fs::remove_dir_all(&path).map_err(XtaskError::io(&path))?;
        }
    }
    Ok(current)
}

pub fn mark_entry_used(cache: &StateCache, key: &str) -> Result<(), XtaskError> {
    let current = entry(cache, key);
    if current.is_dir() { mark_used(&current) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use build_record::ImageCacheSettings;

    use super::*;

    const DOCKERFILE: &str = "kernel/build/Dockerfile";
    const RECIPE: &str = "kernel/build/toolchain.sh";
    const PATCH: &str = "kernel/linker/0001.patch";
    const UNRELATED: [&str; 6] = [
        "kernel/build/linux.sh",
        "kernel/build/linux-tree.sh",
        "kernel/build/build.sh",
        "kernel/linux/commit",
        "kernel/linux/version",
        "kernel/patches/linux/0001.patch",
    ];

    fn write(root: &Path, file: &str, content: &str) {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn repository() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        for file in [DOCKERFILE, RECIPE, PATCH].into_iter().chain(UNRELATED) {
            write(root.path(), file, "original");
        }
        root
    }

    fn cache_in(directory: &Path) -> StateCache {
        StateCache::open(&ImageCacheSettings { directory: directory.display().to_string(), limit_gib: 1 })
            .unwrap()
    }

    #[test]
    fn the_key_changes_with_the_container_the_pins_and_each_linker_patch() {
        let root = repository();
        let original = key(root.path()).unwrap();
        for file in [DOCKERFILE, RECIPE, PATCH] {
            write(root.path(), file, "changed");
            assert_ne!(key(root.path()).unwrap(), original, "{file}");
            write(root.path(), file, "original");
        }
        write(root.path(), "kernel/linker/0002.patch", "a new patch");
        assert_ne!(key(root.path()).unwrap(), original);
    }

    #[test]
    fn the_key_ignores_what_only_the_kernel_build_reads() {
        let root = repository();
        let original = key(root.path()).unwrap();
        for file in UNRELATED {
            write(root.path(), file, "changed");
            assert_eq!(key(root.path()).unwrap(), original, "{file}");
        }
    }

    #[test]
    fn a_stale_toolchain_of_an_old_recipe_goes_and_the_current_one_and_fresh_ones_stay() {
        let directory = tempfile::tempdir().unwrap();
        let cache = cache_in(directory.path());
        let (current, fresh, old) = (entry(&cache, "current"), entry(&cache, "fresh"), entry(&cache, "old"));
        for path in [&current, &fresh, &old] {
            fs::create_dir_all(path).unwrap();
        }
        mark_used(&fresh).unwrap();
        let long_ago = SystemTime::now() - STALE_AFTER - Duration::from_hours(1);
        mark_used(&old).unwrap();
        fs::File::options().write(true).open(old.join(USED_MARKER)).unwrap().set_modified(long_ago).unwrap();
        assert_eq!(prepare(&cache, "current").unwrap(), current);
        assert!(current.is_dir() && fresh.is_dir() && !old.exists());
    }

    #[test]
    fn a_toolchain_nobody_marked_used_is_stale_and_other_cache_files_are_left_alone() {
        let now = SystemTime::now();
        assert!(stale(None, now));
        assert!(!stale(Some(now), now));
        let directory = tempfile::tempdir().unwrap();
        let cache = cache_in(directory.path());
        let image = directory.path().join("package-phase-abc.img");
        fs::write(&image, "image").unwrap();
        prepare(&cache, "current").unwrap();
        assert!(image.is_file());
    }
}
