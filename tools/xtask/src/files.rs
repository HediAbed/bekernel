use std::fs;
use std::path::{Path, PathBuf};

use crate::XtaskError;

pub fn recreate_directory(directory: &Path) -> Result<(), XtaskError> {
    if directory.exists() {
        fs::remove_dir_all(directory).map_err(XtaskError::io(directory))?;
    }
    fs::create_dir_all(directory).map_err(XtaskError::io(directory))
}

pub fn require_regular_file(path: &Path) -> Result<(), XtaskError> {
    let metadata = fs::symlink_metadata(path).map_err(XtaskError::io(path))?;
    if metadata.is_file() { Ok(()) } else { Err(XtaskError::NotRegularFile(path.to_path_buf())) }
}

pub fn copy_file(source: &Path, target: &Path) -> Result<(), XtaskError> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(XtaskError::io(parent))?;
    }
    fs::copy(source, target).map(drop).map_err(XtaskError::io(source))
}

pub fn files_below(directory: &Path) -> Result<Vec<PathBuf>, XtaskError> {
    let mut found = Vec::new();
    for entry in fs::read_dir(directory).map_err(XtaskError::io(directory))? {
        let entry = entry.map_err(XtaskError::io(directory))?;
        let path = entry.path();
        if entry.file_type().map_err(XtaskError::io(&path))?.is_dir() {
            found.extend(files_below(&path)?);
        } else {
            found.push(path);
        }
    }
    found.sort();
    Ok(found)
}

pub fn copy_directory(source: &Path, target: &Path) -> Result<(), XtaskError> {
    fs::create_dir_all(target).map_err(XtaskError::io(target))?;
    for entry in fs::read_dir(source).map_err(XtaskError::io(source))? {
        let entry = entry.map_err(XtaskError::io(source))?;
        let from = entry.path();
        let to = target.join(entry.file_name());
        if entry.file_type().map_err(XtaskError::io(&from))?.is_dir() {
            copy_directory(&from, &to)?;
        } else {
            copy_file(&from, &to)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_every_file_below_a_directory_in_order() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir_all(root.path().join("b/c")).unwrap();
        fs::write(root.path().join("b/c/two.js"), "").unwrap();
        fs::write(root.path().join("a.js"), "").unwrap();
        let found = files_below(root.path()).unwrap();
        assert_eq!(found, vec![root.path().join("a.js"), root.path().join("b/c/two.js")]);
    }

    #[test]
    fn empties_a_directory_that_exists_and_creates_one_that_does_not() {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("host/core");
        recreate_directory(&directory).unwrap();
        fs::write(directory.join("stale.js"), "").unwrap();
        recreate_directory(&directory).unwrap();
        assert!(directory.is_dir());
        assert!(!directory.join("stale.js").exists());
    }

    #[test]
    fn copies_a_directory_with_everything_below_it() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("linker");
        fs::create_dir_all(source.join("devices")).unwrap();
        fs::write(source.join("router.js"), "router").unwrap();
        fs::write(source.join("devices/input.js"), "input").unwrap();
        let target = root.path().join("host/bekernel");
        copy_directory(&source, &target).unwrap();
        assert_eq!(fs::read_to_string(target.join("router.js")).unwrap(), "router");
        assert_eq!(fs::read_to_string(target.join("devices/input.js")).unwrap(), "input");
    }

    #[test]
    fn copies_a_file_into_a_directory_that_does_not_exist_yet() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("favicon.svg");
        fs::write(&source, "icon").unwrap();
        let target = root.path().join("site/src/page/favicon.svg");
        copy_file(&source, &target).unwrap();
        assert_eq!(fs::read_to_string(target).unwrap(), "icon");
    }

    #[test]
    fn a_regular_file_passes_and_a_link_or_a_directory_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let real = root.path().join("layer.tar");
        fs::write(&real, "tar").unwrap();
        let link = root.path().join("link.tar");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(require_regular_file(&real).is_ok());
        assert!(matches!(require_regular_file(&link), Err(XtaskError::NotRegularFile(_))));
        assert!(matches!(require_regular_file(root.path()), Err(XtaskError::NotRegularFile(_))));
        assert!(require_regular_file(&root.path().join("missing")).is_err());
    }
}
