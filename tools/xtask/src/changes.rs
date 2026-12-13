use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

use crate::{XtaskError, process};

const GIT: &str = "git";
const MAIN_BRANCH: &str = "main";
const MERGE_BASE: [&str; 3] = ["merge-base", "HEAD", MAIN_BRANCH];
const DIFF_AGAINST_WORKTREE: [&str; 4] = ["diff", "--name-only", "--no-renames", "-z"];
const UNTRACKED: [&str; 4] = ["ls-files", "--others", "--exclude-standard", "-z"];
const PATH_END: char = '\0';
const GIT_DEADLINE: Duration = Duration::from_secs(30);

fn paths_of(listing: &str) -> Vec<String> {
    listing.split(PATH_END).filter(|path| !path.is_empty()).map(str::to_owned).collect()
}

fn merge_base(root: &Path) -> Result<String, XtaskError> {
    Ok(process::tool(root, GIT, &MERGE_BASE, GIT_DEADLINE)?.trim().to_owned())
}

pub fn since_main(root: &Path) -> Result<Vec<String>, XtaskError> {
    let base = merge_base(root)?;
    let mut diff = DIFF_AGAINST_WORKTREE.to_vec();
    diff.push(&base);
    let tracked = process::tool(root, GIT, &diff, GIT_DEADLINE)?;
    let untracked = process::tool(root, GIT, &UNTRACKED, GIT_DEADLINE)?;
    let changed: BTreeSet<String> = paths_of(&tracked).into_iter().chain(paths_of(&untracked)).collect();
    Ok(changed.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::process::Command;

    use super::*;

    fn git(root: &Path, arguments: &[&str]) {
        let status = Command::new(GIT)
            .current_dir(root)
            .args(["-c", "user.name=test", "-c", "user.email=test@example.com"])
            .args(arguments)
            .status()
            .unwrap();
        assert!(status.success(), "git {arguments:?}");
    }

    fn write(root: &Path, file: &str, content: &str) {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn repository() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        git(root.path(), &["init", "--quiet", "--initial-branch", MAIN_BRANCH]);
        write(root.path(), "a.rs", "a");
        write(root.path(), "gone.rs", "gone");
        git(root.path(), &["add", "."]);
        git(root.path(), &["commit", "--quiet", "-m", "base"]);
        git(root.path(), &["checkout", "--quiet", "-b", "work"]);
        root
    }

    #[test]
    fn a_clean_branch_has_no_changes() {
        let root = repository();
        assert_eq!(since_main(root.path()).unwrap(), Vec::<String>::new());
    }

    #[test]
    fn lists_committed_edited_staged_deleted_and_untracked_paths_once() {
        let root = repository();
        write(root.path(), "committed.rs", "c");
        git(root.path(), &["add", "."]);
        git(root.path(), &["commit", "--quiet", "-m", "work"]);
        write(root.path(), "a.rs", "edited");
        write(root.path(), "staged.rs", "s");
        git(root.path(), &["add", "staged.rs"]);
        fs::remove_file(root.path().join("gone.rs")).unwrap();
        write(root.path(), "dir/untracked.rs", "u");
        let expected = ["a.rs", "committed.rs", "dir/untracked.rs", "gone.rs", "staged.rs"];
        assert_eq!(since_main(root.path()).unwrap(), expected);
    }

    #[test]
    fn a_missing_main_branch_is_an_error_the_caller_answers_with_a_full_run() {
        let root = tempfile::tempdir().unwrap();
        git(root.path(), &["init", "--quiet", "--initial-branch", "other"]);
        write(root.path(), "a.rs", "a");
        git(root.path(), &["add", "."]);
        git(root.path(), &["commit", "--quiet", "-m", "base"]);
        assert!(since_main(root.path()).is_err());
    }
}
