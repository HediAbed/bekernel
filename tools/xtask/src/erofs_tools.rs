use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use build_record::{PinnedDownload, sha256_hex};

use crate::image_cache::StateCache;
use crate::workspace::Workspace;
use crate::{XtaskError, download, files, process};

const ENTRY_PREFIX: &str = "erofs-tools-";
const PARTIAL_SUFFIX: &str = "partial";
const KEY_LENGTH: usize = 16;
const ROOT_DIRECTORY: &str = "root";
const DOWNLOAD_DIRECTORY: &str = "downloads";
const DATA_MEMBER: &str = "data.tar.xz";
const AR: &str = "ar";
const UNPACK_DEADLINE: Duration = Duration::from_mins(1);
const LIBRARY_DIRECTORY: &str = "usr/lib/x86_64-linux-gnu";
const LOADER_FILE: &str = "usr/lib/x86_64-linux-gnu/ld-linux-x86-64.so.2";
const BINARY_DIRECTORY: &str = "usr/bin";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCommand {
    pub loader: PathBuf,
    pub library: PathBuf,
    pub program: PathBuf,
}

pub fn command(root: &Path, program: &str) -> ToolCommand {
    ToolCommand {
        loader: root.join(LOADER_FILE),
        library: root.join(LIBRARY_DIRECTORY),
        program: root.join(BINARY_DIRECTORY).join(program),
    }
}

fn key(packages: &[PinnedDownload]) -> String {
    let lines: Vec<String> =
        packages.iter().map(|package| format!("{} {}", package.url, package.sha256)).collect();
    sha256_hex(lines.join("\n").as_bytes())[..KEY_LENGTH].to_owned()
}

fn file_name(package: &PinnedDownload) -> &str {
    package.url.rsplit('/').next().unwrap_or(&package.url)
}

fn unpack(archive: &Path, partial: &Path) -> Result<(), XtaskError> {
    let (archive_name, root) = (archive.to_string_lossy(), partial.join(ROOT_DIRECTORY));
    process::tool(partial, AR, &["x", &archive_name, DATA_MEMBER], UNPACK_DEADLINE)?;
    let data = partial.join(DATA_MEMBER);
    let (data_name, root_name) = (data.to_string_lossy(), root.to_string_lossy());
    process::tool(
        partial,
        process::TAR,
        &["--extract", "--file", &data_name, "--directory", &root_name],
        UNPACK_DEADLINE,
    )?;
    fs::remove_file(&data).map_err(XtaskError::io(&data))
}

fn assemble(partial: &Path, packages: &[PinnedDownload]) -> Result<(), XtaskError> {
    let downloads = partial.join(DOWNLOAD_DIRECTORY);
    fs::create_dir_all(partial.join(ROOT_DIRECTORY)).map_err(XtaskError::io(partial))?;
    fs::create_dir_all(&downloads).map_err(XtaskError::io(&downloads))?;
    for package in packages {
        let archive = downloads.join(file_name(package));
        download::fetch_verified(&package.url, &package.sha256, &archive)?;
        unpack(&archive, partial)?;
    }
    fs::remove_dir_all(&downloads).map_err(XtaskError::io(&downloads))
}

fn publish(partial: &Path, entry: &Path) -> Result<(), XtaskError> {
    match fs::rename(partial, entry) {
        Ok(()) => Ok(()),
        Err(error) if entry.is_dir() && error.kind() != ErrorKind::NotFound => {
            fs::remove_dir_all(partial).map_err(XtaskError::io(partial))
        }
        Err(error) => Err(XtaskError::Io { path: entry.to_owned(), source: error }),
    }
}

pub fn for_workspace(workspace: &Workspace) -> Result<PathBuf, XtaskError> {
    let cache = StateCache::open(&workspace.settings.image.cache)?;
    ensure_installed(&cache, &workspace.settings.erofs.package)
}

pub fn ensure_installed(cache: &StateCache, packages: &[PinnedDownload]) -> Result<PathBuf, XtaskError> {
    cache.prepare()?;
    let entry = cache.directory().join(format!("{ENTRY_PREFIX}{}", key(packages)));
    let root = entry.join(ROOT_DIRECTORY);
    if root.is_dir() {
        return Ok(root);
    }
    let partial = entry.with_extension(format!("{}.{PARTIAL_SUFFIX}", std::process::id()));
    files::recreate_directory(&partial)?;
    let installed = assemble(&partial, packages).and_then(|()| publish(&partial, &entry));
    if installed.is_err() {
        fs::remove_dir_all(&partial).ok();
    }
    installed.map(|()| root)
}

#[cfg(test)]
mod tests {
    use build_record::{ImageCacheSettings, Sha256Hex};

    use super::*;
    use crate::desktop_pins::desktop_pins;

    const TOOL_FILE: &str = "usr/bin/tool";

    fn cache_in(directory: &Path) -> StateCache {
        StateCache::open(&ImageCacheSettings { directory: directory.display().to_string(), limit_gib: 1 })
            .unwrap()
    }

    fn deb_with_tool(directory: &Path, name: &str) -> PinnedDownload {
        let staging = directory.join(format!("{name}-tree"));
        fs::create_dir_all(staging.join("usr/bin")).unwrap();
        fs::write(staging.join(TOOL_FILE), name).unwrap();
        let data = directory.join(DATA_MEMBER);
        let status = std::process::Command::new(crate::process::TAR)
            .args(["--create", "--xz", "--file"])
            .arg(&data)
            .arg("--directory")
            .arg(&staging)
            .arg(".")
            .status()
            .unwrap();
        assert!(status.success());
        let deb = directory.join(format!("{name}.deb"));
        let status = std::process::Command::new(AR)
            .current_dir(directory)
            .arg("rc")
            .arg(&deb)
            .arg(DATA_MEMBER)
            .status()
            .unwrap();
        assert!(status.success());
        fs::remove_file(&data).unwrap();
        let bytes = fs::read(&deb).unwrap();
        PinnedDownload {
            url: format!("file://{}", deb.display()),
            sha256: Sha256Hex::try_from(sha256_hex(&bytes)).unwrap(),
        }
    }

    #[test]
    fn unpacks_every_pinned_package_into_one_tree_and_reuses_it() {
        let work = tempfile::tempdir().unwrap();
        let first = deb_with_tool(work.path(), "first");
        let cache = cache_in(&work.path().join("cache"));
        let root = ensure_installed(&cache, std::slice::from_ref(&first)).unwrap();
        assert_eq!(fs::read_to_string(root.join(TOOL_FILE)).unwrap(), "first");
        fs::write(root.join(TOOL_FILE), "kept").unwrap();
        assert_eq!(ensure_installed(&cache, &[first]).unwrap(), root);
        assert_eq!(fs::read_to_string(root.join(TOOL_FILE)).unwrap(), "kept");
    }

    #[test]
    fn a_different_set_of_packages_is_a_different_tree() {
        let work = tempfile::tempdir().unwrap();
        let first = deb_with_tool(work.path(), "first");
        let second = deb_with_tool(work.path(), "second");
        let cache = cache_in(&work.path().join("cache"));
        let one = ensure_installed(&cache, std::slice::from_ref(&first)).unwrap();
        let two = ensure_installed(&cache, &[first, second]).unwrap();
        assert_ne!(one, two);
        assert_eq!(fs::read_to_string(two.join(TOOL_FILE)).unwrap(), "second");
    }

    #[test]
    fn a_package_with_the_wrong_hash_leaves_no_tree_behind() {
        let work = tempfile::tempdir().unwrap();
        let mut package = deb_with_tool(work.path(), "first");
        package.sha256 = Sha256Hex::try_from(sha256_hex(b"other")).unwrap();
        let cache = cache_in(&work.path().join("cache"));
        assert!(matches!(
            ensure_installed(&cache, std::slice::from_ref(&package)),
            Err(XtaskError::ToolDownload { .. })
        ));
        let entry = cache.directory().join(format!("{ENTRY_PREFIX}{}", key(&[package])));
        assert!(!entry.join(ROOT_DIRECTORY).exists());
    }

    #[test]
    fn the_pinned_erofs_utils_package_is_the_version_the_image_identity_names() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap();
        let version = desktop_pins().erofs_builder.erofs_utils_version;
        let settings = build_record::Settings::load(&root.join("build.toml")).unwrap();
        let wanted = format!("erofs-utils_{version}_amd64.deb");
        assert!(settings.erofs.package.iter().any(|package| file_name(package) == wanted), "{wanted}");
    }

    #[test]
    fn runs_a_tool_through_the_loader_and_libraries_of_its_own_tree() {
        let tool = command(Path::new("/cache/erofs/root"), "fsck.erofs");
        assert_eq!(tool.loader, Path::new("/cache/erofs/root/usr/lib/x86_64-linux-gnu/ld-linux-x86-64.so.2"));
        assert_eq!(tool.library, Path::new("/cache/erofs/root/usr/lib/x86_64-linux-gnu"));
        assert_eq!(tool.program, Path::new("/cache/erofs/root/usr/bin/fsck.erofs"));
    }

    #[test]
    fn names_a_downloaded_file_by_the_last_part_of_its_address() {
        let package = PinnedDownload {
            url: "https://example.invalid/pool/libc6_2.41_amd64.deb".to_owned(),
            sha256: Sha256Hex::try_from(sha256_hex(b"x")).unwrap(),
        };
        assert_eq!(file_name(&package), "libc6_2.41_amd64.deb");
    }
}
