use std::fs;
use std::path::{Path, PathBuf};

use crate::workspace::Workspace;
use crate::{XtaskError, bridge, files, kernel_jobs, loader_core, process};

pub const KERNEL_FILE_NAME: &str = "bekernel.wasm";
const MACHINE_FILE_NAME: &str = "machine.wasm";
const CPU_FILE_NAME: &str = "cpu.wasm";
const PAGE_FILE_NAME: &str = "page.wasm";
const WORKLET_FILE_NAME: &str = "worklet.wasm";
pub const MACHINE_PACKAGE: &str = "bekernel-host-machine";
pub const CPU_PACKAGE: &str = "bekernel-host-cpu";
pub const PAGE_PACKAGE: &str = "bekernel-host-page";
pub const WORKLET_PACKAGE: &str = "bekernel-host-worklet";
pub const TESTS_PACKAGE: &str = "bekernel-host-tests";
const NOT_SITE_EXTENSIONS: [&str; 1] = ["rs"];
const NOT_SITE_FILES: [&str; 1] = ["Cargo.toml"];

pub const LINKED_PACKAGES: [&str; 15] = [
    "device-block",
    "device-input",
    "device-net-stack",
    "device-sound",
    "device-virtio",
    "device-virtio-gpu",
    "device-vsock",
    "device-wasi",
    "bekernel-host-core",
    "bekernel-host-browser",
    MACHINE_PACKAGE,
    CPU_PACKAGE,
    PAGE_PACKAGE,
    WORKLET_PACKAGE,
    TESTS_PACKAGE,
];

pub fn install_module(
    workspace: &Workspace,
    host: &Path,
    package: &str,
    file_name: &str,
    bridged: bool,
) -> Result<(), XtaskError> {
    let built = process::build_device(workspace, package)?;
    let installed = host.join(file_name);
    let module = fs::read(&built).map_err(XtaskError::io(&built))?;
    let content = if bridged { bridge::with_bridge_sections(&module)? } else { module };
    fs::write(&installed, content).map_err(XtaskError::io(&installed))
}

fn is_site_file(relative: &Path) -> bool {
    let is_document = relative == Path::new(crate::site::SITE_DOCUMENT);
    let is_source = relative
        .extension()
        .is_some_and(|extension| NOT_SITE_EXTENSIONS.iter().any(|source| extension == *source));
    let is_manifest =
        relative.file_name().is_some_and(|name| NOT_SITE_FILES.iter().any(|file| name == *file));
    !is_document && !is_source && !is_manifest
}

fn copy_static_files(source: &Path, host: &Path) -> Result<(), XtaskError> {
    for file in files::files_below(source)? {
        let relative = file.strip_prefix(source).unwrap_or(&file);
        if is_site_file(relative) {
            files::copy_file(&file, &host.join(relative))?;
        }
    }
    Ok(())
}

pub fn generate(workspace: &Workspace) -> Result<(), XtaskError> {
    let source = workspace.host_source_directory();
    let host = workspace.host_directory();
    files::recreate_directory(&host)?;
    copy_static_files(&source, &host)?;
    install_module(workspace, &host, MACHINE_PACKAGE, MACHINE_FILE_NAME, true)?;
    install_module(workspace, &host, CPU_PACKAGE, CPU_FILE_NAME, true)?;
    install_module(workspace, &host, PAGE_PACKAGE, PAGE_FILE_NAME, false)?;
    install_module(workspace, &host, WORKLET_PACKAGE, WORKLET_FILE_NAME, false)?;
    let core = host.join(loader_core::FILE_NAME);
    fs::write(&core, loader_core::module()?).map_err(XtaskError::io(&core))?;
    let kernel = workspace.kernel_bundle();
    fs::copy(&kernel, host.join(KERNEL_FILE_NAME)).map_err(XtaskError::io(&kernel))?;
    kernel_jobs::derive_smp_kernel(&kernel, &workspace.smp_kernel())?;
    Ok(())
}

pub fn page_document(workspace: &Workspace) -> PathBuf {
    workspace.host_source_directory().join(crate::site::SITE_DOCUMENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_the_sources_the_document_and_the_manifests_out_of_the_site() {
        for kept in ["page/style.css", "page/favicon.svg", "loader/start.js", "loader/sound-worklet.js"] {
            assert!(is_site_file(Path::new(kept)), "{kept}");
        }
        for left_out in ["index.html", "page/main.rs", "core/src/lib.rs", "machine/Cargo.toml"] {
            assert!(!is_site_file(Path::new(left_out)), "{left_out}");
        }
    }
}
