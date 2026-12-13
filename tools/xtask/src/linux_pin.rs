use std::fs;
use std::path::{Path, PathBuf};

use crate::linux_release::Version;
use crate::{XtaskError, files};

const PIN_DIRECTORY: &str = "kernel/linux";
const REPOSITORY_FILE: &str = "repository";
const VERSION_FILE: &str = "version";
const COMMIT_FILE: &str = "commit";
const PATCH_DIRECTORY: &str = "kernel/patches/linux";
const PATCH_EXTENSION: &str = "patch";
const TREE_SCRIPT: &str = "kernel/build/linux-tree.sh";
const COMMIT_ID_LENGTH: usize = 40;
const EXPECTED_REPOSITORY: &str = "the location of a git repository";
const EXPECTED_VERSION: &str = "a Linux release tag such as v7.3.4";
const EXPECTED_COMMIT: &str = "a full commit ID in lower case";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinuxPin {
    pub repository: String,
    pub version: Version,
    pub commit: String,
}

fn pinned(root: &Path, file: &str) -> Result<(PathBuf, String), XtaskError> {
    let path = Path::new(PIN_DIRECTORY).join(file);
    let content = fs::read_to_string(root.join(&path)).map_err(XtaskError::io(&path))?;
    Ok((path, content.trim().to_owned()))
}

fn is_commit_id(text: &str) -> bool {
    text.len() == COMMIT_ID_LENGTH && text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn invalid(file: PathBuf, value: String, expected: &'static str) -> XtaskError {
    XtaskError::PinFile { file, value, expected }
}

impl LinuxPin {
    pub fn read(root: &Path) -> Result<Self, XtaskError> {
        let (file, repository) = pinned(root, REPOSITORY_FILE)?;
        if repository.is_empty() || repository.contains(char::is_whitespace) {
            return Err(invalid(file, repository, EXPECTED_REPOSITORY));
        }
        let (file, version) = pinned(root, VERSION_FILE)?;
        let Some(version) = Version::parse(&version) else {
            return Err(invalid(file, version, EXPECTED_VERSION));
        };
        let (file, commit) = pinned(root, COMMIT_FILE)?;
        if !is_commit_id(&commit) {
            return Err(invalid(file, commit, EXPECTED_COMMIT));
        }
        Ok(Self { repository, version, commit })
    }
}

pub fn patch_directory(root: &Path) -> PathBuf {
    root.join(PATCH_DIRECTORY)
}

pub fn tree_script(root: &Path) -> PathBuf {
    root.join(TREE_SCRIPT)
}

pub fn patch_files(directory: &Path) -> Result<Vec<PathBuf>, XtaskError> {
    let mut found = files::files_below(directory)?;
    found.retain(|file| file.extension().is_some_and(|extension| extension == PATCH_EXTENSION));
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPOSITORY: &str = "https://git.example.org/linux.git";
    const COMMIT: &str = "7595a62d45ee1a2297eafa5f2ef5d0a45142d84d";

    fn pins(repository: &str, version: &str, commit: &str) -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join(PIN_DIRECTORY);
        fs::create_dir_all(&directory).unwrap();
        for (file, content) in [(REPOSITORY_FILE, repository), (VERSION_FILE, version), (COMMIT_FILE, commit)]
        {
            fs::write(directory.join(file), content).unwrap();
        }
        root
    }

    #[test]
    fn reads_the_three_pins_whatever_surrounds_them() {
        let root = pins(&format!("{REPOSITORY}\n"), " v7.3.4", &format!("{COMMIT}\n"));
        let pin = LinuxPin::read(root.path()).unwrap();
        assert_eq!(pin.repository, REPOSITORY);
        assert_eq!(pin.version.to_string(), "v7.3.4");
        assert_eq!(pin.commit, COMMIT);
    }

    #[test]
    fn names_the_file_that_holds_a_value_that_is_no_use() {
        let cases = [
            (pins("", "v7.3.4", COMMIT), "repository"),
            (pins(REPOSITORY, "7.3.4", COMMIT), "version"),
            (pins(REPOSITORY, "v7.3.4", &COMMIT[1..]), "commit"),
            (pins(REPOSITORY, "v7.3.4", &COMMIT.to_uppercase()), "commit"),
        ];
        for (root, file) in cases {
            match LinuxPin::read(root.path()) {
                Err(XtaskError::PinFile { file: found, .. }) => {
                    assert_eq!(found, Path::new(PIN_DIRECTORY).join(file));
                }
                other => panic!("{file}: {other:?}"),
            }
        }
    }

    #[test]
    fn lists_only_the_patches_in_order() {
        let root = tempfile::tempdir().unwrap();
        for name in ["0002-second.patch", "0001-first.patch", "notes.txt", "0010-tenth.patch"] {
            fs::write(root.path().join(name), "").unwrap();
        }
        let names: Vec<String> = patch_files(root.path())
            .unwrap()
            .iter()
            .map(|file| file.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["0001-first.patch", "0002-second.patch", "0010-tenth.patch"]);
    }
}
