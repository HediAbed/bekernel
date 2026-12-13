use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use crate::linux_pin::{self, LinuxPin};
use crate::linux_tree::absolute;
use crate::workspace::Workspace;
use crate::{XtaskError, files, process};

const GIT: &str = "git";
const FORMAT_PATCH: [&str; 9] = [
    "format-patch",
    "--quiet",
    "--no-signature",
    "--zero-commit",
    "--full-index",
    "--no-numbered",
    "--no-renames",
    "--no-base",
    "--no-encode-email-headers",
];
const OUTPUT_FLAG: &str = "-o";
const RANGE_END: &str = "HEAD";
const RANGE_SEPARATOR: &str = "..";
const GIT_CONFIGURATION_VARIABLES: [&str; 2] = ["GIT_CONFIG_GLOBAL", "GIT_CONFIG_SYSTEM"];
const NO_GIT_CONFIGURATION: &str = "/dev/null";
const STAGING_DIRECTORY: &str = "kernel-patches";
const FORMAT_DEADLINE: Duration = Duration::from_mins(2);

pub fn export(tree: &Path, base: &str, staging: &Path) -> Result<Vec<PathBuf>, XtaskError> {
    files::recreate_directory(staging)?;
    let mut command = Command::new(GIT);
    command.arg("-C").arg(tree).args(FORMAT_PATCH).arg(OUTPUT_FLAG).arg(staging);
    command.arg(format!("{base}{RANGE_SEPARATOR}{RANGE_END}"));
    for variable in GIT_CONFIGURATION_VARIABLES {
        command.env(variable, NO_GIT_CONFIGURATION);
    }
    process::run(command, GIT, FORMAT_DEADLINE)?;
    let written = linux_pin::patch_files(staging)?;
    if written.is_empty() {
        return Err(XtaskError::NoPatchCommits { tree: tree.to_owned(), base: base.to_owned() });
    }
    Ok(written)
}

pub fn install(staging: &Path, patches: &Path) -> Result<(), XtaskError> {
    files::recreate_directory(patches)?;
    files::copy_directory(staging, patches)
}

pub fn kernel_patches(
    workspace: &Workspace,
    directory: &Path,
    out: &mut impl Write,
) -> Result<(), XtaskError> {
    let tree = absolute(directory)?;
    let pin = LinuxPin::read(&workspace.root)?;
    let staging = workspace.target.join(STAGING_DIRECTORY);
    let written = export(&tree, &pin.commit, &staging)?;
    let patches = linux_pin::patch_directory(&workspace.root);
    install(&staging, &patches)?;
    writeln!(out, "wrote {} patches for the commit {} to {}", written.len(), pin.commit, patches.display())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::linux_tree::{TreeSpec, make};

    const TREE_ROOT_DEPTH: usize = 2;
    const AUTHOR_DATE: &str = "2026-11-15T10:16:09+00:00";
    const AUTHOR_TIME: u64 = 1_794_737_769;

    fn git(directory: &Path, arguments: &[&str]) -> String {
        let output = Command::new(GIT)
            .current_dir(directory)
            .env("GIT_AUTHOR_NAME", "Ada Author")
            .env("GIT_AUTHOR_EMAIL", "ada@example.org")
            .env("GIT_AUTHOR_DATE", AUTHOR_DATE)
            .env("GIT_COMMITTER_NAME", "Someone Else")
            .env("GIT_COMMITTER_EMAIL", "else@example.org")
            .args(arguments)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    fn script() -> PathBuf {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(TREE_ROOT_DEPTH).unwrap();
        linux_pin::tree_script(root)
    }

    fn upstream() -> (tempfile::TempDir, String) {
        let root = tempfile::tempdir().unwrap();
        git(root.path(), &["init", "--quiet"]);
        fs::write(root.path().join("a.c"), "one\ntwo\nthree\n").unwrap();
        git(root.path(), &["add", "."]);
        git(root.path(), &["commit", "--quiet", "-m", "Linux 1.0"]);
        let commit = git(root.path(), &["rev-parse", "HEAD"]);
        (root, commit)
    }

    fn tree_on(upstream: &Path, commit: &str, patches: &Path, directory: &Path) -> Result<(), XtaskError> {
        let repository = upstream.to_string_lossy();
        make(&script(), &TreeSpec { directory, repository: &repository, reference: commit, patches })
    }

    fn contents(files: &[PathBuf]) -> Vec<(std::ffi::OsString, Vec<u8>)> {
        files.iter().map(|file| (file.file_name().unwrap().to_owned(), fs::read(file).unwrap())).collect()
    }

    #[test]
    fn a_tree_made_from_exported_patches_exports_the_same_bytes_and_holds_the_same_files() {
        let (upstream, base) = upstream();
        let scratch = tempfile::tempdir().unwrap();
        let no_patches = scratch.path().join("none");
        fs::create_dir(&no_patches).unwrap();
        let first = scratch.path().join("first");
        tree_on(upstream.path(), &base, &no_patches, &first).unwrap();
        fs::write(first.join("a.c"), "one\n2\nthree\n").unwrap();
        fs::write(first.join("b.c"), "new\n").unwrap();
        git(&first, &["add", "."]);
        git(&first, &["commit", "--quiet", "-m", "wasm: change a, add b", "-m", "A second paragraph."]);
        let exported = export(&first, &base, &scratch.path().join("staged-first")).unwrap();
        install(&scratch.path().join("staged-first"), &scratch.path().join("installed")).unwrap();

        let second = scratch.path().join("second");
        tree_on(upstream.path(), &base, &scratch.path().join("installed"), &second).unwrap();
        let again = export(&second, &base, &scratch.path().join("staged-second")).unwrap();

        assert_eq!(contents(&exported), contents(&again));
        assert_eq!(git(&first, &["rev-parse", "HEAD^{tree}"]), git(&second, &["rev-parse", "HEAD^{tree}"]));
        assert_eq!(
            git(&second, &["log", "-1", "--format=%an|%ae|%at"]),
            format!("Ada Author|ada@example.org|{AUTHOR_TIME}")
        );
        assert_eq!(git(&second, &["log", "-1", "--format=%cn|%ce|%ct"]), "bekernel|bekernel@localhost|0");
    }

    #[test]
    fn a_patch_that_does_not_apply_is_named_and_stops_the_tree() {
        let (upstream, base) = upstream();
        let scratch = tempfile::tempdir().unwrap();
        let patches = scratch.path().join("patches");
        fs::create_dir(&patches).unwrap();
        let first = scratch.path().join("first");
        tree_on(upstream.path(), &base, &patches, &first).unwrap();
        fs::write(first.join("a.c"), "one\n2\nthree\n").unwrap();
        git(&first, &["commit", "--quiet", "-a", "-m", "wasm: change a"]);
        export(&first, &base, &scratch.path().join("staged")).unwrap();
        install(&scratch.path().join("staged"), &patches).unwrap();

        let (other, other_base) = {
            let root = tempfile::tempdir().unwrap();
            git(root.path(), &["init", "--quiet"]);
            fs::write(root.path().join("a.c"), "unrelated\n").unwrap();
            git(root.path(), &["add", "."]);
            git(root.path(), &["commit", "--quiet", "-m", "Linux 2.0"]);
            let commit = git(root.path(), &["rev-parse", "HEAD"]);
            (root, commit)
        };
        let failure =
            tree_on(other.path(), &other_base, &patches, &scratch.path().join("second")).unwrap_err();
        match failure {
            XtaskError::Tool { output, .. } => {
                assert_eq!(
                    crate::linux_tree::failed_patch(&output),
                    Some("0001-wasm-change-a.patch"),
                    "{output}"
                );
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn exporting_nothing_is_refused_instead_of_emptying_the_patches() {
        let (upstream, base) = upstream();
        let scratch = tempfile::tempdir().unwrap();
        let no_patches = scratch.path().join("none");
        fs::create_dir(&no_patches).unwrap();
        let tree = scratch.path().join("tree");
        tree_on(upstream.path(), &base, &no_patches, &tree).unwrap();
        let result = export(&tree, &base, &scratch.path().join("staged"));
        assert!(matches!(result, Err(XtaskError::NoPatchCommits { .. })));
    }

    #[test]
    fn installing_replaces_the_patches_that_were_there() {
        let scratch = tempfile::tempdir().unwrap();
        let installed = scratch.path().join("installed");
        fs::create_dir(&installed).unwrap();
        fs::write(installed.join("0001-old.patch"), "old").unwrap();
        let staged = scratch.path().join("staged");
        fs::create_dir(&staged).unwrap();
        fs::write(staged.join("0001-new.patch"), "new").unwrap();
        install(&staged, &installed).unwrap();
        assert!(!installed.join("0001-old.patch").exists());
        assert_eq!(fs::read_to_string(installed.join("0001-new.patch")).unwrap(), "new");
    }
}
