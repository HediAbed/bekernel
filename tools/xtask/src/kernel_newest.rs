use std::fs;
use std::io::Write;
use std::path::Path;
use std::time::Duration;

use crate::image_cache::StateCache;
use crate::linux_pin::{self, LinuxPin};
use crate::linux_release::{Candidate, Release, candidates, parse_releases};
use crate::linux_tree::{TreeSpec, failed_patch, make};
use crate::workspace::Workspace;
use crate::{XtaskError, process};

const GIT: &str = "git";
const LIST_TAGS: [&str; 3] = ["ls-remote", "--tags", "--"];
const RELEASE_TAGS: &str = "refs/tags/v*";
const TAG_REFERENCE_PREFIX: &str = "refs/tags/";
const LIST_DEADLINE: Duration = Duration::from_mins(2);
const SCRATCH_DIRECTORY: &str = "kernel-newest";

#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    Applies,
    FailsAt(String),
}

fn outcome(result: Result<(), XtaskError>) -> Result<Outcome, XtaskError> {
    match result {
        Ok(()) => Ok(Outcome::Applies),
        Err(XtaskError::Tool { program, output }) => match failed_patch(&output) {
            Some(patch) => Ok(Outcome::FailsAt(patch.to_owned())),
            None => Err(XtaskError::Tool { program, output }),
        },
        Err(other) => Err(other),
    }
}

fn line(candidate: &Candidate, pin: &LinuxPin, outcome: &Outcome) -> String {
    let Release { version, commit } = candidate.release;
    let result = match outcome {
        Outcome::Applies => "applies".to_owned(),
        Outcome::FailsAt(patch) => format!("{patch} does not apply"),
    };
    format!("{version} {commit} ({}): {result}", candidate.roles(pin.version))
}

fn listed_releases(root: &Path, pin: &LinuxPin) -> Result<Vec<Release>, XtaskError> {
    let mut arguments = LIST_TAGS.to_vec();
    arguments.extend([pin.repository.as_str(), RELEASE_TAGS]);
    let listing = process::tool(root, GIT, &arguments, LIST_DEADLINE)?;
    let releases = parse_releases(&listing);
    if releases.is_empty() {
        return Err(XtaskError::NoReleases { repository: pin.repository.clone() });
    }
    match releases.iter().find(|release| release.version == pin.version) {
        Some(release) if release.commit == pin.commit => Ok(releases),
        listed => Err(XtaskError::PinDisagrees {
            repository: pin.repository.clone(),
            version: pin.version.to_string(),
            pinned: pin.commit.clone(),
            listed: listed.map_or_else(|| "no such tag".to_owned(), |release| release.commit.clone()),
        }),
    }
}

fn report(
    workspace: &Workspace,
    pin: &LinuxPin,
    releases: &[Release],
    scratch: &Path,
    out: &mut impl Write,
) -> Result<(), XtaskError> {
    let script = linux_pin::tree_script(&workspace.root);
    let patches = linux_pin::patch_directory(&workspace.root);
    for candidate in candidates(releases, pin.version) {
        let reference = format!("{TAG_REFERENCE_PREFIX}{}", candidate.release.version);
        let spec = TreeSpec {
            directory: scratch,
            repository: &pin.repository,
            reference: &reference,
            patches: &patches,
        };
        let result = outcome(make(&script, &spec))?;
        writeln!(out, "{}", line(&candidate, pin, &result))?;
        out.flush()?;
    }
    Ok(())
}

pub fn run(workspace: &Workspace, out: &mut impl Write) -> Result<(), XtaskError> {
    let pin = LinuxPin::read(&workspace.root)?;
    let releases = listed_releases(&workspace.root, &pin)?;
    let cache = StateCache::open(&workspace.settings.image.cache)?;
    cache.prepare()?;
    let scratch = cache.directory().join(SCRATCH_DIRECTORY);
    remove_scratch(&scratch)?;
    let reported = report(workspace, &pin, &releases, &scratch, out);
    remove_scratch(&scratch)?;
    reported
}

fn remove_scratch(scratch: &Path) -> Result<(), XtaskError> {
    if scratch.exists() {
        fs::remove_dir_all(scratch).map_err(XtaskError::io(scratch))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux_release::Version;

    const COMMIT: &str = "5555555555555555555555555555555555555555";

    fn pin() -> LinuxPin {
        LinuxPin {
            repository: "https://git.example.org/linux.git".to_owned(),
            version: Version::parse("v7.3.4").unwrap(),
            commit: COMMIT.to_owned(),
        }
    }

    fn tool_failure(output: &str) -> XtaskError {
        XtaskError::Tool { program: "linux-tree.sh".to_owned(), output: output.to_owned() }
    }

    #[test]
    fn a_tree_that_was_made_means_the_patches_apply() {
        assert_eq!(outcome(Ok(())).unwrap(), Outcome::Applies);
    }

    #[test]
    fn a_failure_that_names_a_patch_is_an_answer_and_any_other_failure_is_an_error() {
        let named = tool_failure("Patch failed at 0007\ndoes not apply: 0007-mm-x.patch");
        assert_eq!(outcome(Err(named)).unwrap(), Outcome::FailsAt("0007-mm-x.patch".to_owned()));
        let unreachable = tool_failure("fatal: unable to access 'https://git.example.org/linux.git/'");
        assert!(matches!(outcome(Err(unreachable)), Err(XtaskError::Tool { .. })));
        assert!(matches!(outcome(Err(XtaskError::NoBuildId)), Err(XtaskError::NoBuildId)));
    }

    #[test]
    fn prints_one_line_per_version_with_its_commit_and_what_became_of_the_patches() {
        let releases = [
            Release { version: Version::parse("v7.3.9").unwrap(), commit: "9".repeat(40) },
            Release { version: Version::parse("v7.4.1").unwrap(), commit: "a".repeat(40) },
        ];
        let found = candidates(&releases, pin().version);
        assert_eq!(
            line(&found[0], &pin(), &Outcome::Applies),
            format!("v7.4.1 {} (newest release): applies", "a".repeat(40))
        );
        assert_eq!(
            line(&found[1], &pin(), &Outcome::FailsAt("0012-sched-x.patch".to_owned())),
            format!(
                "v7.3.9 {} (newest of the 7.3 series): 0012-sched-x.patch does not apply",
                "9".repeat(40)
            )
        );
    }
}
