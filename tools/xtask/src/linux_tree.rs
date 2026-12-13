use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use crate::linux_pin::{self, LinuxPin};
use crate::workspace::Workspace;
use crate::{XtaskError, process};

const TREE_DEADLINE: Duration = Duration::from_mins(30);
const FAILED_PATCH_MARKER: &str = "does not apply:";

#[derive(Debug, Clone, Copy)]
pub struct TreeSpec<'a> {
    pub directory: &'a Path,
    pub repository: &'a str,
    pub reference: &'a str,
    pub patches: &'a Path,
}

pub fn make(script: &Path, spec: &TreeSpec) -> Result<(), XtaskError> {
    let mut command = Command::new(script);
    command.arg(spec.directory).arg(spec.repository).arg(spec.reference).arg(spec.patches);
    process::run(command, &script.to_string_lossy(), TREE_DEADLINE).map(drop)
}

pub fn failed_patch(output: &str) -> Option<&str> {
    output.lines().find_map(|line| line.strip_prefix(FAILED_PATCH_MARKER)).map(str::trim)
}

pub fn absolute(directory: &Path) -> Result<PathBuf, XtaskError> {
    std::path::absolute(directory).map_err(XtaskError::io(directory))
}

fn require_unused(directory: &Path) -> Result<(), XtaskError> {
    let taken = || XtaskError::TreeDirectoryTaken(directory.to_owned());
    match fs::read_dir(directory) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Ok(mut entries) => entries.next().is_none().then_some(()).ok_or_else(taken),
        Err(_) => Err(taken()),
    }
}

pub fn kernel_tree(workspace: &Workspace, directory: &Path, out: &mut impl Write) -> Result<(), XtaskError> {
    let directory = absolute(directory)?;
    require_unused(&directory)?;
    let pin = LinuxPin::read(&workspace.root)?;
    let patches = linux_pin::patch_directory(&workspace.root);
    let spec = TreeSpec {
        directory: &directory,
        repository: &pin.repository,
        reference: &pin.commit,
        patches: &patches,
    };
    make(&linux_pin::tree_script(&workspace.root), &spec)?;
    let count = linux_pin::patch_files(&patches)?.len();
    writeln!(
        out,
        "{}: Linux {} at commit {} with {count} patches",
        directory.display(),
        pin.version,
        pin.commit
    )?;
    writeln!(
        out,
        "to update the patch files, commit the changes in this directory and run cargo xtask kernel-patches {}",
        directory.display()
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_patch_the_script_reports() {
        let output =
            "error: patch failed: a.c:3\nPatch failed at 0003 mm: x\ndoes not apply: 0003-mm-x.patch\n";
        assert_eq!(failed_patch(output), Some("0003-mm-x.patch"));
        assert_eq!(failed_patch("fatal: unable to access the repository"), None);
    }

    #[test]
    fn a_tree_goes_where_nothing_is_or_where_a_directory_is_empty() {
        let root = tempfile::tempdir().unwrap();
        assert!(require_unused(&root.path().join("missing")).is_ok());
        assert!(require_unused(root.path()).is_ok());
        fs::write(root.path().join("work.c"), "").unwrap();
        assert!(matches!(require_unused(root.path()), Err(XtaskError::TreeDirectoryTaken(_))));
        assert!(matches!(
            require_unused(&root.path().join("work.c")),
            Err(XtaskError::TreeDirectoryTaken(_))
        ));
    }
}
