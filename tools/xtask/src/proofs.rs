use std::collections::BTreeMap;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::steps::{Problems, Step, run_steps};
use crate::workspace::Workspace;
use crate::{XtaskError, files, process};

type Snapshot = BTreeMap<PathBuf, Vec<u8>>;

const SCENARIO: &str = "state";
const LEAN_PACKAGE: &str = "State";
const KANI_PACKAGE: &str = "kwemu-state-proofs";
const PROOF_DIRECTORY: &str = "proofs";
const LEAN_DIRECTORY: &str = "lean";
const TOOLCHAIN_FILE: &str = "lean-toolchain";
const TOOLCHAIN_PREFIX: &str = "leanprover/lean4:v";
const EXTRACTION_NAME: &str = "Extraction";
const LEAN_EXTENSION: &str = "lean";
const VERIFICATION_DIRECTORY: &str = "Verification";
const AUDIT_DIRECTORY: &str = "proofs";
const AUDIT_FILE: &str = "Audit.lean";
const AUDIT_IMPORT: &str = "import State\n";
const HAX_VERSION: &str = "0.5.0";
const HAX_VERSION_MARKER: &str = "version=";
const KANI_VERSION: &str = "0.68.0";
const PROBE_DEADLINE: Duration = Duration::from_mins(1);
const LEAN_DEADLINE: Duration = Duration::from_mins(60);
const KANI_DEADLINE: Duration = Duration::from_mins(30);
const SORRY_WARNING: &str = "declaration uses `sorry`";
const THEOREM_KEYWORDS: [&str; 2] = ["theorem ", "lemma "];
const TRUSTED_AXIOMS: [&str; 4] = ["propext", "Classical.choice", "Quot.sound", "Lean.ofReduceBool"];
const BV_DECIDE_AXIOM_INFIX: &str = "._native.bv_decide.ax_";
const AXIOMS_OPENER: &str = "depends on axioms: [";
const AXIOMS_CLOSER: char = ']';
const AXIOM_SEPARATOR: char = ',';
const KANI_SUMMARY: &str = "Complete - ";
const KANI_SUCCESS_MARKER: &str = " successfully verified harnesses, ";
const KANI_FAILURE_MARKER: &str = " failures, ";
const KANI_TOTAL_MARKER: &str = " total";
const UNKNOWN_SUBCOMMAND: &str = "no such command";
const LEAN_INSTALL_HINT: &str = "install elan, then run `lake --version` inside proofs/state/lean";
const HAX_INSTALL_HINT: &str = "install cargo-hax 0.5.0";
const KANI_INSTALL_HINT: &str =
    "run `cargo install --locked kani-verifier --version 0.68.0` then `cargo kani setup`";

const STEPS: [(&str, Step); 4] = [
    ("extracted Lean files are up to date", extraction),
    ("Lean proofs build without sorry", lean_build),
    ("Lean proofs use only trusted axioms", axioms),
    ("Kani harnesses pass", kani),
];

#[derive(Debug, PartialEq, Eq)]
struct KaniSummary {
    verified: usize,
    failed: usize,
    total: usize,
}

fn lean_directory(workspace: &Workspace) -> PathBuf {
    workspace.root.join(PROOF_DIRECTORY).join(SCENARIO).join(LEAN_DIRECTORY)
}

fn package_directory(workspace: &Workspace) -> PathBuf {
    lean_directory(workspace).join(LEAN_PACKAGE)
}

fn lean_version(toolchain: &str) -> Option<&str> {
    toolchain.trim().strip_prefix(TOOLCHAIN_PREFIX)
}

fn hax_version_problem(output: &str) -> Option<String> {
    let expected = format!("{HAX_VERSION_MARKER}{HAX_VERSION}");
    let found = output.lines().any(|line| line.trim() == expected);
    (!found).then(|| format!("cargo hax is not version {HAX_VERSION}: {HAX_INSTALL_HINT}"))
}

fn kani_version_problem(output: &str) -> Option<String> {
    (!output.contains(KANI_VERSION))
        .then(|| format!("cargo kani is not version {KANI_VERSION}: {KANI_INSTALL_HINT}"))
}

fn lake_version_problem(output: &str, toolchain: &str) -> Option<String> {
    let expected = lean_version(toolchain)?;
    (!output.contains(expected)).then(|| format!("lake does not run Lean {expected}: {LEAN_INSTALL_HINT}"))
}

fn unavailable(program: &str, hint: &str, error: &XtaskError) -> String {
    match error {
        XtaskError::Spawn { source, .. } if source.kind() == ErrorKind::NotFound => {
            format!("{program} is not installed: {hint}")
        }
        XtaskError::Tool { output, .. } if output.contains(UNKNOWN_SUBCOMMAND) => {
            format!("{program} is not installed: {hint}")
        }
        other => format!("{program} could not report its version: {other}"),
    }
}

fn probe(
    directory: &Path,
    program: &str,
    arguments: &[&str],
    hint: &str,
    judge: impl FnOnce(&str) -> Option<String>,
) -> Option<String> {
    let reported = process::tool(directory, program, arguments, PROBE_DEADLINE);
    match reported {
        Ok(output) => judge(&output),
        Err(error) => Some(unavailable(program, hint, &error)),
    }
}

fn pin_problems(workspace: &Workspace) -> Result<Problems, XtaskError> {
    let lean = lean_directory(workspace);
    let toolchain_path = lean.join(TOOLCHAIN_FILE);
    let toolchain = fs::read_to_string(&toolchain_path).map_err(XtaskError::io(&toolchain_path))?;
    let problems = [
        probe(&workspace.root, "cargo", &["hax", "--version"], HAX_INSTALL_HINT, hax_version_problem),
        probe(&workspace.root, "cargo", &["kani", "--version"], KANI_INSTALL_HINT, kani_version_problem),
        probe(&lean, "lake", &["--version"], LEAN_INSTALL_HINT, |output| {
            lake_version_problem(output, &toolchain)
        }),
    ];
    Ok(problems.into_iter().flatten().collect())
}

fn read_snapshot(directory: &Path, loose: &Path) -> Result<Snapshot, XtaskError> {
    let mut snapshot = Snapshot::new();
    let mut paths = files::files_below(directory)?;
    paths.push(loose.to_owned());
    for path in paths {
        if let Some(bytes) = read_if_present(&path)? {
            snapshot.insert(path, bytes);
        }
    }
    Ok(snapshot)
}

fn read_if_present(path: &Path) -> Result<Option<Vec<u8>>, XtaskError> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(XtaskError::Io { path: path.to_owned(), source: error }),
    }
}

fn stale_paths(before: &Snapshot, after: &Snapshot) -> Vec<PathBuf> {
    let changed = after.iter().filter(|(path, bytes)| before.get(*path) != Some(bytes));
    let removed = before.keys().filter(|path| !after.contains_key(*path));
    let mut stale: Vec<PathBuf> = changed.map(|(path, _)| path.clone()).chain(removed.cloned()).collect();
    stale.sort();
    stale
}

fn restore(before: &Snapshot, after: &Snapshot) -> Result<(), XtaskError> {
    for path in after.keys().filter(|path| !before.contains_key(*path)) {
        fs::remove_file(path).map_err(XtaskError::io(path))?;
    }
    for (path, bytes) in before {
        fs::write(path, bytes).map_err(XtaskError::io(path))?;
    }
    Ok(())
}

fn stale_problem(root: &Path, path: &Path) -> String {
    let shown = path.strip_prefix(root).unwrap_or(path).display();
    format!("{shown} is outdated, run `cargo hax extract {SCENARIO}` and commit the result")
}

fn extraction(workspace: &Workspace) -> Result<Problems, XtaskError> {
    let package = package_directory(workspace);
    let loose = package.join(EXTRACTION_NAME).with_extension(LEAN_EXTENSION);
    let before = read_snapshot(&package.join(EXTRACTION_NAME), &loose)?;
    process::cargo(&workspace.root, &["hax", "extract", SCENARIO])?;
    let after = read_snapshot(&package.join(EXTRACTION_NAME), &loose)?;
    let stale = stale_paths(&before, &after);
    if !stale.is_empty() {
        restore(&before, &after)?;
    }
    Ok(stale.iter().map(|path| stale_problem(&workspace.root, path)).collect())
}

fn sorry_problems(build_output: &str) -> Problems {
    build_output
        .lines()
        .filter(|line| line.contains(SORRY_WARNING))
        .map(|line| format!("unfinished proof: {}", line.trim()))
        .collect()
}

fn lean_build(workspace: &Workspace) -> Result<Problems, XtaskError> {
    let output = process::tool(&lean_directory(workspace), "lake", &["build"], LEAN_DEADLINE)?;
    Ok(sorry_problems(&output))
}

fn declared_name(line: &str) -> Option<&str> {
    let rest = THEOREM_KEYWORDS.iter().find_map(|keyword| line.strip_prefix(keyword))?;
    rest.split_whitespace().next()
}

fn theorem_names(source: &str) -> Vec<&str> {
    source.lines().filter_map(declared_name).collect()
}

fn audit_source(names: &[String]) -> String {
    let prints: Vec<String> = names.iter().map(|name| format!("#print axioms {name}\n")).collect();
    format!("{AUDIT_IMPORT}{}", prints.concat())
}

fn axiom_listings(output: &str) -> Vec<(&str, Vec<&str>)> {
    let mut listings = Vec::new();
    let mut rest = output;
    while let Some(position) = rest.find(AXIOMS_OPENER) {
        let (head, tail) = rest.split_at(position);
        let name = head.rsplit('\'').nth(1).unwrap_or_default();
        let body = &tail[AXIOMS_OPENER.len()..];
        let end = body.find(AXIOMS_CLOSER).unwrap_or(body.len());
        let axioms = body[..end].split(AXIOM_SEPARATOR).map(str::trim).filter(|axiom| !axiom.is_empty());
        listings.push((name, axioms.collect()));
        rest = &body[end..];
    }
    listings
}

fn is_trusted(axiom: &str) -> bool {
    TRUSTED_AXIOMS.contains(&axiom) || axiom.contains(BV_DECIDE_AXIOM_INFIX)
}

fn axiom_problems(output: &str, expected: &[String]) -> Problems {
    let listings = axiom_listings(output);
    let mut problems: Problems = listings
        .iter()
        .flat_map(|(name, axioms)| {
            axioms
                .iter()
                .filter(|axiom| !is_trusted(axiom))
                .map(move |axiom| format!("{name} depends on the untrusted axiom {axiom}"))
        })
        .collect();
    let silent = |name: &&String| !output.contains(&format!("'{name}'"));
    problems
        .extend(expected.iter().filter(silent).map(|name| format!("the axioms of {name} were not checked")));
    problems
}

fn verification_sources(workspace: &Workspace) -> Result<Vec<String>, XtaskError> {
    let directory = package_directory(workspace).join(VERIFICATION_DIRECTORY);
    let mut sources = Vec::new();
    for path in files::files_below(&directory)? {
        if path.extension().is_some_and(|extension| extension == LEAN_EXTENSION) {
            sources.push(fs::read_to_string(&path).map_err(XtaskError::io(&path))?);
        }
    }
    Ok(sources)
}

fn axioms(workspace: &Workspace) -> Result<Problems, XtaskError> {
    let sources = verification_sources(workspace)?;
    let names: Vec<String> =
        sources.iter().flat_map(|source| theorem_names(source)).map(str::to_owned).collect();
    let audit = workspace.target.join(AUDIT_DIRECTORY).join(AUDIT_FILE);
    files::recreate_directory(audit.parent().unwrap_or(&workspace.target))?;
    fs::write(&audit, audit_source(&names)).map_err(XtaskError::io(&audit))?;
    let audit_path = audit.to_string_lossy();
    let output = process::tool(
        &lean_directory(workspace),
        "lake",
        &["env", "lean", audit_path.as_ref()],
        LEAN_DEADLINE,
    )?;
    Ok(axiom_problems(&output, &names))
}

fn count_before<'a>(text: &'a str, marker: &str) -> Option<(usize, &'a str)> {
    let end = text.find(marker)?;
    let start = text[..end].rfind(|character: char| !character.is_ascii_digit()).map_or(0, |at| at + 1);
    let count = text[start..end].parse().ok()?;
    Some((count, &text[end + marker.len()..]))
}

fn kani_summary(output: &str) -> Option<KaniSummary> {
    let line = output.lines().find(|line| line.starts_with(KANI_SUMMARY))?;
    let (verified, rest) = count_before(line, KANI_SUCCESS_MARKER)?;
    let (failed, rest) = count_before(rest, KANI_FAILURE_MARKER)?;
    let (total, _) = count_before(rest, KANI_TOTAL_MARKER)?;
    Some(KaniSummary { verified, failed, total })
}

fn kani_problems(output: &str) -> Problems {
    match kani_summary(output) {
        Some(summary) if summary.failed == 0 && summary.verified == summary.total && summary.total > 0 => {
            Vec::new()
        }
        Some(summary) => vec![format!(
            "Kani verified {} of {} harnesses, {} failed",
            summary.verified, summary.total, summary.failed
        )],
        None => vec!["the output of Kani does not contain a summary".to_owned()],
    }
}

fn kani(workspace: &Workspace) -> Result<Problems, XtaskError> {
    let output =
        process::tool(&workspace.root, "cargo", &["kani", "--package", KANI_PACKAGE], KANI_DEADLINE)?;
    Ok(kani_problems(&output))
}

pub fn run(workspace: &Workspace, out: &mut impl Write) -> Result<(), XtaskError> {
    let missing = pin_problems(workspace)?;
    if !missing.is_empty() {
        return Err(XtaskError::ProofToolsMissing(missing.join("\n")));
    }
    match run_steps(workspace, &STEPS, |_| true, out)? {
        0 => Ok(()),
        failed => Err(XtaskError::ProofsFailed(failed)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(entries: &[(&str, &str)]) -> Snapshot {
        entries.iter().map(|(path, text)| (PathBuf::from(path), text.as_bytes().to_vec())).collect()
    }

    #[test]
    fn reads_the_lean_version_out_of_the_toolchain_file() {
        assert_eq!(lean_version("leanprover/lean4:v4.35.0\n"), Some("4.35.0"));
        assert_eq!(lean_version("stable"), None);
    }

    #[test]
    fn accepts_only_the_pinned_tool_versions() {
        assert_eq!(hax_version_problem("hax \nversion=0.5.0\ncommit=abc\n"), None);
        assert!(hax_version_problem("hax \nversion=0.4.2\n").is_some());
        assert!(hax_version_problem("version=0.5.01\n").is_some());
        assert_eq!(kani_version_problem("Kani Rust Verifier 0.68.0 (cargo plugin)"), None);
        assert!(kani_version_problem("Kani Rust Verifier 0.67.0 (cargo plugin)").is_some());
        let lake = "Lake version 5.0.0 (Lean version 4.35.0)";
        assert_eq!(lake_version_problem(lake, "leanprover/lean4:v4.35.0"), None);
        assert!(lake_version_problem(lake, "leanprover/lean4:v4.36.0").is_some());
    }

    #[test]
    fn names_a_missing_program_and_how_to_install_it() {
        let missing = XtaskError::Spawn {
            program: "lake".to_owned(),
            source: std::io::Error::from(ErrorKind::NotFound),
        };
        let message = unavailable("lake", LEAN_INSTALL_HINT, &missing);
        assert!(message.starts_with("lake is not installed: "), "{message}");
        assert!(message.contains(LEAN_INSTALL_HINT));
        let absent = XtaskError::Tool {
            program: "cargo hax --version".to_owned(),
            output: "error: no such command: `hax`".to_owned(),
        };
        assert!(
            unavailable("cargo hax", HAX_INSTALL_HINT, &absent).starts_with("cargo hax is not installed: ")
        );
        let broken = XtaskError::Tool { program: "lake".to_owned(), output: "boom".to_owned() };
        assert!(unavailable("lake", LEAN_INSTALL_HINT, &broken).contains("could not report its version"));
    }

    #[test]
    fn finds_changed_added_and_removed_extraction_files() {
        let before = snapshot(&[("a.lean", "one"), ("b.lean", "two"), ("c.lean", "three")]);
        let after = snapshot(&[("a.lean", "one"), ("b.lean", "changed"), ("d.lean", "new")]);
        assert_eq!(
            stale_paths(&before, &after),
            vec![PathBuf::from("b.lean"), PathBuf::from("c.lean"), PathBuf::from("d.lean")]
        );
        assert_eq!(stale_paths(&before, &before), Vec::<PathBuf>::new());
    }

    #[test]
    fn restores_the_files_a_stale_extraction_overwrote() {
        let root = tempfile::tempdir().unwrap();
        let kept = root.path().join("kept.lean");
        let added = root.path().join("added.lean");
        fs::write(&kept, "regenerated").unwrap();
        fs::write(&added, "new").unwrap();
        let before = Snapshot::from([(kept.clone(), b"committed".to_vec())]);
        let after = read_snapshot(root.path(), &root.path().join("none.lean")).unwrap();
        restore(&before, &after).unwrap();
        assert_eq!(fs::read_to_string(&kept).unwrap(), "committed");
        assert!(!added.exists());
    }

    #[test]
    fn reports_every_unfinished_proof_in_the_build_output() {
        let output = "warning: Decode/Verification/A.lean:3:8: declaration uses `sorry`\nBuild completed successfully\n";
        assert_eq!(sorry_problems(output).len(), 1);
        assert_eq!(sorry_problems("Build completed successfully\n"), Vec::<String>::new());
    }

    #[test]
    fn collects_theorem_and_lemma_names() {
        let source = "import Hax\n\ntheorem sign_extend_spec (x : U64) :\n    True := by\n  trivial\nlemma helper : True := trivial\n  theorem indented : True := trivial\n";
        assert_eq!(theorem_names(source), vec!["sign_extend_spec", "helper"]);
    }

    #[test]
    fn writes_one_axiom_print_per_theorem() {
        let names = vec!["a".to_owned(), "b".to_owned()];
        assert_eq!(audit_source(&names), "import State\n#print axioms a\n#print axioms b\n");
    }

    #[test]
    fn accepts_trusted_axioms_and_rejects_the_others() {
        let names = vec!["good".to_owned(), "bad".to_owned(), "plain".to_owned()];
        let output = "'good' depends on axioms: [propext, Classical.choice, Quot.sound, Lean.ofReduceBool, good._native.bv_decide.ax_1_5]\n'bad' depends on axioms: [propext, sorryAx,\n  Decode.assumed]\n'plain' does not depend on any axioms\n";
        assert_eq!(
            axiom_problems(output, &names),
            vec![
                "bad depends on the untrusted axiom sorryAx",
                "bad depends on the untrusted axiom Decode.assumed"
            ]
        );
    }

    #[test]
    fn reports_a_theorem_the_audit_never_printed() {
        let names = vec!["lost".to_owned()];
        assert_eq!(axiom_problems("", &names), vec!["the axioms of lost were not checked"]);
    }

    #[test]
    fn reads_the_kani_harness_summary() {
        let output = "noise\nComplete - 4 successfully verified harnesses, 0 failures, 4 total.\n";
        assert_eq!(kani_summary(output), Some(KaniSummary { verified: 4, failed: 0, total: 4 }));
        assert_eq!(kani_problems(output), Vec::<String>::new());
    }

    #[test]
    fn fails_on_kani_failures_and_on_a_missing_summary() {
        let failing = "Complete - 3 successfully verified harnesses, 1 failures, 4 total.\n";
        assert_eq!(kani_problems(failing), vec!["Kani verified 3 of 4 harnesses, 1 failed"]);
        assert_eq!(kani_problems("compiler error\n"), vec!["the output of Kani does not contain a summary"]);
        let empty = "Complete - 0 successfully verified harnesses, 0 failures, 0 total.\n";
        assert_eq!(kani_problems(empty).len(), 1);
    }
}
