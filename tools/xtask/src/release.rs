use std::io::{self, Write};

use crate::checks::{self, CHECKS};
use crate::image::{self, CacheUse};
use crate::steps::{Problems, Step, run_steps};
use crate::workspace::Workspace;
use crate::{XtaskError, erofs_tools, host, image_compare, kernel, process};

const IMAGE_FROM_ZERO_WORK: &str = "release-image-work";
const IMAGE_FROM_ZERO: &str = "release-image";
const REPORTED_DIFFERENCES: usize = 40;

const STEPS: [(&str, Step); 4] = [
    ("rebuilt kernel file matches the current kernel file", kernel_rebuild),
    ("rebuilt desktop image matches the current image", image_from_zero),
    ("desktop tests", desktop_tests),
    ("browser tests", browser_run),
];

fn kernel_rebuild(workspace: &Workspace) -> Result<Problems, XtaskError> {
    let built = kernel::build(workspace, false)?;
    match kernel::verify(workspace, &built, &mut io::sink()) {
        Err(XtaskError::KernelDiffers(difference)) => Ok(vec![difference]),
        other => other.map(|()| Problems::new()),
    }
}

fn shortened(mut differences: Problems) -> Problems {
    let hidden = differences.len().saturating_sub(REPORTED_DIFFERENCES);
    differences.truncate(REPORTED_DIFFERENCES);
    if hidden > 0 {
        differences.push(format!("and {hidden} more differences"));
    }
    differences
}

fn image_from_zero(workspace: &Workspace) -> Result<Problems, XtaskError> {
    let work = workspace.target.join(IMAGE_FROM_ZERO_WORK);
    let layers = workspace.target.join(IMAGE_FROM_ZERO);
    image::build_into(workspace, &work, &layers, CacheUse::Ignore, &mut io::sink())?;
    let differences = image_compare::compare(workspace, &workspace.layers_directory(), &layers, false)?;
    Ok(shortened(differences))
}

fn desktop_tests(workspace: &Workspace) -> Result<Problems, XtaskError> {
    host::generate(workspace)?;
    process::desktop_tests(workspace, &erofs_tools::for_workspace(workspace)?).map(|_| Problems::new())
}

fn browser_run(workspace: &Workspace) -> Result<Problems, XtaskError> {
    Ok(checks::read_browser_report(&checks::browser_report(workspace)?)?.problems)
}

pub fn run(workspace: &Workspace, out: &mut impl Write) -> Result<(), XtaskError> {
    let everything = |_: &str| true;
    let failed =
        run_steps(workspace, &CHECKS, everything, out)? + run_steps(workspace, &STEPS, everything, out)?;
    if failed == 0 { Ok(()) } else { Err(XtaskError::ChecksFailed(failed)) }
}
