use std::path::PathBuf;

use crate::workspace::Workspace;
use crate::{XtaskError, files, host};

pub const SITE_HOST_DIRECTORY: &str = "host";
pub const SITE_DOCUMENT: &str = "index.html";

pub fn generate(workspace: &Workspace) -> Result<PathBuf, XtaskError> {
    host::generate(workspace)?;
    let site = workspace.site_directory();
    files::recreate_directory(&site)?;
    files::copy_directory(&workspace.host_directory(), &site.join(SITE_HOST_DIRECTORY))?;
    files::copy_file(&host::page_document(workspace), &site.join(SITE_DOCUMENT))?;
    Ok(site)
}
