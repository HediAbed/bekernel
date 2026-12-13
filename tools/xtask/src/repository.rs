use std::path::Path;
use std::time::Duration;

use crate::{XtaskError, process};

const GIT: &str = "git";
const LIST_FILES: [&str; 5] = ["ls-files", "-z", "--cached", "--others", "--exclude-standard"];
const LISTED_FILE_END: char = '\0';
const GIT_DEADLINE: Duration = Duration::from_secs(30);

pub fn files(root: &Path) -> Result<Vec<String>, XtaskError> {
    let listed = process::tool(root, GIT, &LIST_FILES, GIT_DEADLINE)?;
    Ok(listed.split(LISTED_FILE_END).filter(|file| !file.is_empty()).map(str::to_owned).collect())
}
