use std::io::Write;
use std::time::Instant;

use crate::XtaskError;
use crate::workspace::Workspace;

const PROBLEM_INDENT: &str = "      ";

pub type Problems = Vec<String>;
pub type Step = fn(&Workspace) -> Result<Problems, XtaskError>;

pub fn run_steps(
    workspace: &Workspace,
    steps: &[(&str, Step)],
    wanted: impl Fn(&str) -> bool,
    out: &mut impl Write,
) -> Result<usize, XtaskError> {
    let mut failed = 0;
    for (name, run) in steps {
        if !wanted(name) {
            writeln!(out, "skip  {name}")?;
            continue;
        }
        let started = Instant::now();
        let problems = run(workspace).unwrap_or_else(|error| vec![error.to_string()]);
        let seconds = started.elapsed().as_secs_f64();
        if problems.is_empty() {
            writeln!(out, "ok    {name} ({seconds:.1} s)")?;
            continue;
        }
        failed += 1;
        writeln!(out, "FAIL  {name} ({seconds:.1} s)")?;
        for problem in problems {
            writeln!(out, "{PROBLEM_INDENT}{}", problem.replace('\n', &format!("\n{PROBLEM_INDENT}")))?;
        }
    }
    Ok(failed)
}
