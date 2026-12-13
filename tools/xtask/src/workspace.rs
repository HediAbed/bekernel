use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::path::{Path, PathBuf};

use build_record::{Pins, Settings};
use serde::Deserialize;

use crate::rust_scope::{PackageGraph, Scope};
use crate::{XtaskError, process};

pub const SETTINGS_FILE: &str = "build.toml";
pub const PINS_FILE: &str = "build-pins.toml";
const METADATA: [&str; 5] = ["metadata", "--format-version", "1", "--no-deps", "--locked"];
const HOST_DIRECTORY: &str = "host";
const HOST_SOURCE_DIRECTORY: &str = "host";
const SITE_DIRECTORY: &str = "site";
const IMAGE_WORK_DIRECTORY: &str = "image";
const SCREENSHOT_DIRECTORY: &str = "desktop-screenshots";
pub const SERVER_BINARY: &str = "bekernel-server";
const BROWSER_BINARY: &str = "bekernel-browser";
const DEBUG_DIRECTORY: &str = "debug";
const HOST_TESTS_DIRECTORY: &str = "host-tests";
const VM_BINARY: &str = "bekernel-vm";
const VM_PROFILE_DIRECTORY: &str = "vm";
const TRIAL_KERNEL_VARIABLE: &str = "BEKERNEL_TRIAL_KERNEL";
pub const WASM_TARGET: &str = "wasm32-unknown-unknown";
pub const STATIC_TARGET: &str = "x86_64-unknown-linux-musl";
const ARCHIVE_DIRECTORY: &str = "archive";
const RELEASE_DIRECTORY: &str = "release";
const WASM_EXTENSION: &str = "wasm";
const PACKAGE_WORD_SEPARATOR: char = '-';
const ARTIFACT_WORD_SEPARATOR: &str = "_";
const SMP_KERNEL_FILE: &str = "kernel/bekernel-smp.wasm";
const KERNEL_WORK_DIRECTORY: &str = "kernel-build";
const BUILT_BUNDLE: &str = "output/bundle/bekernel.wasm";
const BUILT_KERNELS_DIRECTORY: &str = "output";
const LOWERED_KERNEL_FILE: &str = "vmlinux32.wasm";
const BUILT_SMP_KERNEL: &str = "kernel/built-smp.wasm";
const COUNTING_BUNDLE: &str = "kernel/counting-bekernel.wasm";
const TOOLS_DEPTH: usize = 2;
const TESTS_DIRECTORY: &str = "tests";
const DESKTOP_BUILD_DIRECTORY: &str = "desktop/build";
const DESKTOP_GUEST_DIRECTORY: &str = "desktop/guest";
const BASE_KERNEL: &str = "single-CPU kernel";
const SMP_KERNEL: &str = "SMP kernel";

#[derive(Debug)]
pub struct Workspace {
    pub root: PathBuf,
    pub target: PathBuf,
    pub settings: Settings,
    pub pins: Pins,
    pub trial_kernel: Option<PathBuf>,
    pub package_directories: BTreeMap<String, PathBuf>,
    pub package_graph: PackageGraph,
    pub unit_test_scope: Scope,
}

#[derive(Debug, Deserialize)]
struct MetadataDependency {
    name: String,
}

#[derive(Debug, Deserialize)]
struct MetadataPackage {
    name: String,
    manifest_path: PathBuf,
    dependencies: Vec<MetadataDependency>,
}

#[derive(Debug, Deserialize)]
struct Metadata {
    target_directory: PathBuf,
    packages: Vec<MetadataPackage>,
}

fn read_metadata(metadata: &str) -> Result<Metadata, XtaskError> {
    serde_json::from_str(metadata).map_err(XtaskError::Metadata)
}

fn package_directories(packages: &[MetadataPackage]) -> BTreeMap<String, PathBuf> {
    packages
        .iter()
        .filter_map(|package| Some((package.name.clone(), package.manifest_path.parent()?.to_path_buf())))
        .collect()
}

fn package_dependencies(packages: &[MetadataPackage]) -> BTreeMap<String, BTreeSet<String>> {
    let members: BTreeSet<&str> = packages.iter().map(|package| package.name.as_str()).collect();
    packages
        .iter()
        .map(|package| {
            let wanted = package.dependencies.iter().filter(|wanted| members.contains(wanted.name.as_str()));
            (package.name.clone(), wanted.map(|wanted| wanted.name.clone()).collect())
        })
        .collect()
}

#[derive(Debug)]
pub struct KernelImage {
    pub name: &'static str,
    pub file: PathBuf,
    pub abi: PathBuf,
    pub sha256: String,
}

impl Workspace {
    pub fn locate() -> Result<Self, XtaskError> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(TOOLS_DEPTH)
            .ok_or(XtaskError::NoWorkspaceRoot)?
            .to_owned();
        let metadata = read_metadata(&process::cargo(&root, &METADATA)?)?;
        let target = metadata.target_directory;
        let settings = Settings::load(&root.join(SETTINGS_FILE))?;
        let pins = Pins::load(&root.join(PINS_FILE))?;
        let trial_kernel = env::var_os(TRIAL_KERNEL_VARIABLE).map(PathBuf::from);
        let package_directories = package_directories(&metadata.packages);
        let package_graph =
            PackageGraph::new(&root, &package_directories, &package_dependencies(&metadata.packages));
        let unit_test_scope = Scope::Everything;
        Ok(Self {
            root,
            target,
            settings,
            pins,
            trial_kernel,
            package_directories,
            package_graph,
            unit_test_scope,
        })
    }

    pub fn package_directory(&self, package: &str) -> Result<PathBuf, XtaskError> {
        self.package_directories
            .get(package)
            .cloned()
            .ok_or_else(|| XtaskError::UnknownPackage(package.to_owned()))
    }

    pub fn kernel_work_directory(&self) -> PathBuf {
        self.target.join(KERNEL_WORK_DIRECTORY)
    }

    pub fn built_bundle(&self) -> PathBuf {
        self.kernel_work_directory().join(BUILT_BUNDLE)
    }

    pub fn built_kernel(&self, variant: &str) -> PathBuf {
        self.kernel_work_directory().join(BUILT_KERNELS_DIRECTORY).join(variant).join(LOWERED_KERNEL_FILE)
    }

    pub fn counting_bundle(&self) -> PathBuf {
        self.target.join(COUNTING_BUNDLE)
    }

    pub fn built_smp_kernel(&self) -> PathBuf {
        self.target.join(BUILT_SMP_KERNEL)
    }

    pub fn server_binary(&self) -> PathBuf {
        self.target.join(RELEASE_DIRECTORY).join(SERVER_BINARY)
    }

    pub fn static_server_binary(&self) -> PathBuf {
        self.target.join(STATIC_TARGET).join(RELEASE_DIRECTORY).join(SERVER_BINARY)
    }

    pub fn archive_directory(&self) -> PathBuf {
        self.target.join(ARCHIVE_DIRECTORY)
    }

    pub fn browser_binary(&self) -> PathBuf {
        self.target.join(DEBUG_DIRECTORY).join(BROWSER_BINARY)
    }

    pub fn vm_binary(&self) -> PathBuf {
        self.target.join(VM_PROFILE_DIRECTORY).join(VM_BINARY)
    }

    pub fn committed_bundle(&self) -> PathBuf {
        self.root.join(self.settings.kernel.bundle.as_str())
    }

    pub fn kernel_bundle(&self) -> PathBuf {
        self.trial_kernel.clone().unwrap_or_else(|| self.committed_bundle())
    }

    pub fn smp_kernel(&self) -> PathBuf {
        self.target.join(SMP_KERNEL_FILE)
    }

    pub fn kernels(&self) -> Vec<KernelImage> {
        let kernel = &self.settings.kernel;
        vec![
            KernelImage {
                name: BASE_KERNEL,
                file: self.kernel_bundle(),
                abi: self.root.join(kernel.abi.as_str()),
                sha256: self.pins.kernel.sha256.to_string(),
            },
            KernelImage {
                name: SMP_KERNEL,
                file: self.smp_kernel(),
                abi: self.root.join(kernel.smp_abi.as_str()),
                sha256: self.pins.kernel.smp_sha256.to_string(),
            },
        ]
    }

    pub fn host_directory(&self) -> PathBuf {
        self.target.join(HOST_DIRECTORY)
    }

    pub fn host_source_directory(&self) -> PathBuf {
        self.root.join(HOST_SOURCE_DIRECTORY)
    }

    pub fn site_directory(&self) -> PathBuf {
        self.target.join(SITE_DIRECTORY)
    }

    pub fn wasm_artifact(&self, package: &str) -> PathBuf {
        let artifact = package.replace(PACKAGE_WORD_SEPARATOR, ARTIFACT_WORD_SEPARATOR);
        self.target.join(WASM_TARGET).join(RELEASE_DIRECTORY).join(artifact).with_extension(WASM_EXTENSION)
    }

    pub fn tests_directory(&self, name: &str) -> PathBuf {
        self.root.join(TESTS_DIRECTORY).join(name)
    }

    pub fn host_tests_site(&self) -> PathBuf {
        self.target.join(HOST_TESTS_DIRECTORY)
    }

    pub fn desktop_build_script(&self, name: &str) -> PathBuf {
        self.root.join(DESKTOP_BUILD_DIRECTORY).join(name)
    }

    pub fn desktop_guest_directory(&self) -> PathBuf {
        self.root.join(DESKTOP_GUEST_DIRECTORY)
    }

    pub fn layers_directory(&self) -> PathBuf {
        self.root.join(self.settings.image.layers.as_path())
    }

    pub fn screenshot_directory(&self) -> PathBuf {
        self.target.join(SCREENSHOT_DIRECTORY)
    }

    pub fn pins_file(&self) -> PathBuf {
        self.root.join(PINS_FILE)
    }

    pub fn image_work_directory(&self) -> PathBuf {
        self.target.join(IMAGE_WORK_DIRECTORY)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_the_target_directory_and_the_package_directories_from_cargo_metadata() {
        let metadata = r#"{"packages":[{"name":"kwemu-decode","manifest_path":"/work/emulator/decode/Cargo.toml","dependencies":[{"name":"kwemu-state"},{"name":"serde"}]},{"name":"kwemu-state","manifest_path":"/work/emulator/state/Cargo.toml","dependencies":[]}],"target_directory":"/var/cache/bekernel/target","version":1}"#;
        let metadata = read_metadata(metadata).unwrap();
        assert_eq!(metadata.target_directory, PathBuf::from("/var/cache/bekernel/target"));
        let directories = package_directories(&metadata.packages);
        assert_eq!(directories["kwemu-decode"], PathBuf::from("/work/emulator/decode"));
        let dependencies = package_dependencies(&metadata.packages);
        assert_eq!(dependencies["kwemu-decode"], BTreeSet::from(["kwemu-state".to_owned()]));
        assert!(dependencies["kwemu-state"].is_empty());
    }

    #[test]
    fn refuses_metadata_without_a_target_directory() {
        assert!(matches!(read_metadata("{\"packages\":[]}"), Err(XtaskError::Metadata(_))));
    }
}
