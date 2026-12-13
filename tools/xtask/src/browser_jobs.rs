use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::workspace::Workspace;
use crate::{XtaskError, files, host, process};

const BROWSER_VARIABLE: &str = "BEKERNEL_BROWSER";
const DEFAULT_BROWSER: &str = "google-chrome";
const PATH_VARIABLE: &str = "PATH";
const EXECUTE_BITS: u32 = 0o111;
const BROWSER_PACKAGE: &str = "bekernel-browser";
const SERVER_PACKAGE: &str = "bekernel-server";
const BUILD_BROWSER: [&str; 4] = ["build", "--locked", "--package", BROWSER_PACKAGE];
const BUILD_SERVER: [&str; 5] = ["build", "--release", "--locked", "--package", SERVER_PACKAGE];
const DESKTOP_COMMAND: &str = "desktop";
const HOST_TESTS_COMMAND: &str = "host-tests";
const BROWSER_FLAG: &str = "--browser";
const SERVER_FLAG: &str = "--server";
const LAYERS_FLAG: &str = "--layers";
const SITE_FLAG: &str = "--site";
const DESKTOP_DEADLINE: Duration = Duration::from_mins(10);
const HOST_TESTS_DEADLINE: Duration = Duration::from_mins(5);
const HARNESS_DIRECTORY: &str = "harness";
const SITE_HOST_DIRECTORY: &str = "host";
const SITE_HARNESS_DIRECTORY: &str = "harness";
const TESTS_FILE_NAME: &str = "tests.wasm";

fn is_executable(path: &Path) -> bool {
    fs::metadata(path)
        .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & EXECUTE_BITS != 0)
}

fn locate(program: &OsStr, search_path: Option<OsString>) -> Option<PathBuf> {
    let direct = Path::new(program);
    if direct.components().count() > 1 {
        return is_executable(direct).then(|| direct.to_path_buf());
    }
    env::split_paths(&search_path?)
        .map(|directory| directory.join(program))
        .find(|candidate| is_executable(candidate))
}

pub fn browser_executable() -> Result<PathBuf, XtaskError> {
    let program = env::var_os(BROWSER_VARIABLE).unwrap_or_else(|| OsString::from(DEFAULT_BROWSER));
    locate(&program, env::var_os(PATH_VARIABLE))
        .ok_or_else(|| XtaskError::BrowserMissing { program: program.to_string_lossy().into_owned() })
}

fn build_browser_driver(workspace: &Workspace) -> Result<PathBuf, XtaskError> {
    process::cargo(&workspace.root, &BUILD_BROWSER)?;
    Ok(workspace.browser_binary())
}

fn build_server(workspace: &Workspace) -> Result<PathBuf, XtaskError> {
    process::cargo(&workspace.root, &BUILD_SERVER)?;
    Ok(workspace.server_binary())
}

#[derive(Debug)]
pub struct Driver {
    program: PathBuf,
    browser: PathBuf,
    server: PathBuf,
    layers: PathBuf,
    root: PathBuf,
}

impl Driver {
    pub fn prepare(workspace: &Workspace, browser: &Path) -> Result<Self, XtaskError> {
        Ok(Self {
            program: build_browser_driver(workspace)?,
            browser: browser.to_path_buf(),
            server: build_server(workspace)?,
            layers: workspace.layers_directory(),
            root: workspace.root.clone(),
        })
    }

    pub fn run(
        &self,
        command: &str,
        site: &Path,
        extra: &[&str],
        deadline: Duration,
    ) -> Result<String, XtaskError> {
        let paths =
            [&self.browser, &self.server, &self.layers, site].map(|path| path.to_string_lossy().into_owned());
        let [browser, server, layers, site] = &paths;
        let mut arguments =
            vec![command, BROWSER_FLAG, browser, SERVER_FLAG, server, LAYERS_FLAG, layers, SITE_FLAG, site];
        arguments.extend_from_slice(extra);
        let program = self.program.to_string_lossy();
        Ok(process::tool(&self.root, &program, &arguments, deadline)?.trim().to_owned())
    }
}

fn run_driver(
    workspace: &Workspace,
    command: &str,
    browser: &Path,
    site: &Path,
    deadline: Duration,
) -> Result<String, XtaskError> {
    Driver::prepare(workspace, browser)?.run(command, site, &[], deadline)
}

pub fn browser_run(workspace: &Workspace, site: &Path) -> Result<String, XtaskError> {
    let browser = browser_executable()?;
    run_driver(workspace, DESKTOP_COMMAND, &browser, site, DESKTOP_DEADLINE)
}

fn assemble_host_site(workspace: &Workspace) -> Result<PathBuf, XtaskError> {
    let assembled = workspace.host_tests_site();
    files::recreate_directory(&assembled)?;
    files::copy_directory(&workspace.host_directory(), &assembled.join(SITE_HOST_DIRECTORY))?;
    files::copy_directory(
        &workspace.tests_directory(HARNESS_DIRECTORY),
        &assembled.join(SITE_HARNESS_DIRECTORY),
    )?;
    let installed = assembled.join(SITE_HOST_DIRECTORY);
    host::install_module(workspace, &installed, host::TESTS_PACKAGE, TESTS_FILE_NAME, true)?;
    Ok(assembled)
}

pub fn device_tests(workspace: &Workspace) -> Result<String, XtaskError> {
    let browser = browser_executable()?;
    let assembled = assemble_host_site(workspace)?;
    run_driver(workspace, HOST_TESTS_COMMAND, &browser, &assembled, HOST_TESTS_DEADLINE)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn executable(directory: &Path, name: &str) -> PathBuf {
        let path = directory.join(name);
        fs::File::create(&path).unwrap().write_all(b"#!/bin/sh\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[test]
    fn finds_a_program_in_the_search_path() {
        let directory = tempfile::tempdir().unwrap();
        let program = executable(directory.path(), "chrome-for-test");
        let found = locate(OsStr::new("chrome-for-test"), Some(directory.path().as_os_str().to_owned()));
        assert_eq!(found, Some(program));
    }

    #[test]
    fn skips_a_file_that_is_not_executable() {
        let directory = tempfile::tempdir().unwrap();
        fs::write(directory.path().join("chrome-for-test"), "").unwrap();
        let found = locate(OsStr::new("chrome-for-test"), Some(directory.path().as_os_str().to_owned()));
        assert_eq!(found, None);
    }

    #[test]
    fn takes_a_path_with_a_directory_as_it_is_without_searching() {
        let directory = tempfile::tempdir().unwrap();
        let program = executable(directory.path(), "chrome-for-test");
        assert_eq!(locate(program.as_os_str(), None), Some(program));
        assert_eq!(locate(directory.path().join("absent").as_os_str(), None), None);
    }

    #[test]
    fn finds_nothing_without_a_search_path() {
        assert_eq!(locate(OsStr::new("chrome-for-test"), None), None);
    }

    #[test]
    fn a_missing_browser_names_the_variable_that_selects_it() {
        let message = XtaskError::BrowserMissing { program: "google-chrome".to_owned() }.to_string();
        assert!(message.contains("google-chrome") && message.contains(BROWSER_VARIABLE), "{message}");
    }
}
