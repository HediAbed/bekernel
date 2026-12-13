use std::fs;
use std::path::Path;
use std::process;

use tempfile::TempDir;

use crate::error::{BrowserError, Outcome};

const OWNER_SEPARATOR: char = '-';
const PROCESS_DIRECTORY: &str = "/proc";

fn owner_of(name: &str, prefix: &str) -> Option<u32> {
    name.strip_prefix(prefix)?.split(OWNER_SEPARATOR).next()?.parse().ok()
}

fn is_running(owner: u32) -> bool {
    Path::new(PROCESS_DIRECTORY).join(owner.to_string()).exists()
}

pub fn create(prefix: &str) -> Outcome<TempDir> {
    let owned = format!("{prefix}{}{OWNER_SEPARATOR}", process::id());
    tempfile::Builder::new().prefix(&owned).tempdir().map_err(BrowserError::io(std::env::temp_dir()))
}

pub fn remove_stale_in(base: &Path, prefix: &str) {
    let Ok(entries) = fs::read_dir(base) else { return };
    for entry in entries.filter_map(Result::ok) {
        let name = entry.file_name();
        let abandoned =
            name.to_str().and_then(|name| owner_of(name, prefix)).is_some_and(|owner| !is_running(owner));
        if abandoned {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

pub fn remove_stale(prefix: &str) {
    remove_stale_in(&std::env::temp_dir(), prefix);
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    const PREFIX: &str = "bekernel-scratch-test-";

    fn finished_process_id() -> u32 {
        let mut child = Command::new("true").spawn().unwrap();
        let id = child.id();
        child.wait().unwrap();
        id
    }

    #[test]
    fn a_scratch_directory_is_named_after_the_process_that_owns_it() {
        let directory = create(PREFIX).unwrap();
        let name = directory.path().file_name().unwrap().to_str().unwrap().to_owned();
        assert_eq!(owner_of(&name, PREFIX), Some(process::id()));
    }

    #[test]
    fn the_directories_of_finished_processes_are_removed_and_the_others_are_kept() {
        let base = tempfile::tempdir().unwrap();
        let abandoned = base.path().join(format!("{PREFIX}{}-x1", finished_process_id()));
        let alive = base.path().join(format!("{PREFIX}{}-x2", process::id()));
        let other = base.path().join("unrelated-directory");
        for directory in [&abandoned, &alive, &other] {
            fs::create_dir(directory).unwrap();
        }
        remove_stale_in(base.path(), PREFIX);
        assert!(!abandoned.exists());
        assert!(alive.exists());
        assert!(other.exists());
    }

    #[test]
    fn a_name_without_an_owner_is_not_taken_for_stale() {
        assert_eq!(owner_of("bekernel-scratch-test-abc-1", PREFIX), None);
        assert_eq!(owner_of("elsewhere-12-1", PREFIX), None);
    }
}
