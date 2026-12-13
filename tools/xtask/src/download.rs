use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use build_record::{Sha256Hex, sha256_hex};

use crate::{XtaskError, process};

const CURL: &str = "curl";
const DOWNLOAD_RETRIES: &str = "3";
const PARTIAL_SUFFIX: &str = ".part";
const DOWNLOAD_DEADLINE: Duration = Duration::from_mins(5);

fn download(url: &str, destination: &Path) -> Result<(), XtaskError> {
    let output = destination.to_string_lossy();
    let arguments = [
        "--fail",
        "--silent",
        "--show-error",
        "--location",
        "--retry",
        DOWNLOAD_RETRIES,
        "--output",
        &output,
        url,
    ];
    process::tool(destination.parent().unwrap_or(destination), CURL, &arguments, DOWNLOAD_DEADLINE).map(drop)
}

fn verified(url: &str, sha256: &Sha256Hex, path: &Path) -> Result<(), XtaskError> {
    let bytes = fs::read(path).map_err(XtaskError::io(path))?;
    let actual = sha256_hex(&bytes);
    if actual == sha256.as_str() {
        return Ok(());
    }
    Err(XtaskError::ToolDownload { url: url.to_owned(), expected: sha256.to_string(), actual })
}

fn partial_path(destination: &Path) -> PathBuf {
    let mut name = destination.as_os_str().to_owned();
    name.push(PARTIAL_SUFFIX);
    PathBuf::from(name)
}

pub fn fetch_verified(url: &str, sha256: &Sha256Hex, destination: &Path) -> Result<(), XtaskError> {
    let partial = partial_path(destination);
    download(url, &partial)?;
    if let Err(mismatch) = verified(url, sha256, &partial) {
        fs::remove_file(&partial).map_err(XtaskError::io(&partial))?;
        return Err(mismatch);
    }
    fs::rename(&partial, destination).map_err(XtaskError::io(&partial))
}

pub fn ensure_verified(url: &str, sha256: &Sha256Hex, destination: &Path) -> Result<(), XtaskError> {
    if destination.is_file() && verified(url, sha256, destination).is_ok() {
        return Ok(());
    }
    fetch_verified(url, sha256, destination)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONTENT: &str = "pinned content";

    fn pin_of(bytes: &[u8]) -> Sha256Hex {
        Sha256Hex::try_from(sha256_hex(bytes)).unwrap()
    }

    fn source_file(directory: &Path) -> String {
        let source = directory.join("source");
        fs::write(&source, CONTENT).unwrap();
        format!("file://{}", source.display())
    }

    #[test]
    fn fetches_a_file_whose_hash_is_the_pinned_one() {
        let directory = tempfile::tempdir().unwrap();
        let url = source_file(directory.path());
        let destination = directory.path().join("fetched");
        fetch_verified(&url, &pin_of(CONTENT.as_bytes()), &destination).unwrap();
        assert_eq!(fs::read_to_string(destination).unwrap(), CONTENT);
    }

    #[test]
    fn keeps_a_file_that_already_has_the_pinned_hash_without_fetching_it() {
        let directory = tempfile::tempdir().unwrap();
        let destination = directory.path().join("present");
        fs::write(&destination, CONTENT).unwrap();
        ensure_verified("file:///nowhere/at/all", &pin_of(CONTENT.as_bytes()), &destination).unwrap();
        assert_eq!(fs::read_to_string(destination).unwrap(), CONTENT);
    }

    #[test]
    fn replaces_a_file_whose_hash_is_not_the_pinned_one() {
        let directory = tempfile::tempdir().unwrap();
        let url = source_file(directory.path());
        let destination = directory.path().join("stale");
        fs::write(&destination, "stale content").unwrap();
        ensure_verified(&url, &pin_of(CONTENT.as_bytes()), &destination).unwrap();
        assert_eq!(fs::read_to_string(destination).unwrap(), CONTENT);
    }

    #[test]
    fn leaves_no_file_behind_when_the_fetched_content_is_wrong() {
        let directory = tempfile::tempdir().unwrap();
        let url = source_file(directory.path());
        let destination = directory.path().join("fetched");
        assert!(fetch_verified(&url, &pin_of(b"something else"), &destination).is_err());
        assert!(!destination.exists());
        assert!(!partial_path(&destination).exists());
    }

    #[test]
    fn refuses_a_file_whose_hash_is_not_the_pinned_one() {
        let directory = tempfile::tempdir().unwrap();
        let url = source_file(directory.path());
        let error =
            fetch_verified(&url, &pin_of(b"something else"), &directory.path().join("fetched")).unwrap_err();
        assert!(matches!(error, XtaskError::ToolDownload { .. }), "{error}");
    }
}
