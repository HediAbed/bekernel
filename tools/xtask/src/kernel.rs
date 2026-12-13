use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use build_record::{Pins, Sha256Hex, sha256_hex};
use kernel_abi::{KernelAbi, read_abi};

use crate::bundle::kernel_build_id;
use crate::image_cache::StateCache;
use crate::workspace::{PINS_FILE, Workspace};
use crate::{XtaskError, host, inputs, kernel_jobs, kernel_toolchain, process};

const BUILD_ALL: &str = "all";
const COUNTERS_FEATURE: &str = "jit-counters";
const FIRST_DIFFERENCE_SAMPLE: usize = 8;

#[derive(Debug)]
pub struct Built {
    pub bundle: PathBuf,
    pub bytes: Vec<u8>,
    pub abi: KernelAbi,
}

impl Built {
    #[must_use]
    pub fn sha256(&self) -> String {
        sha256_hex(&self.bytes)
    }
}

pub fn environment(
    workspace: &Workspace,
    toolchain: &Path,
    counters: bool,
) -> Vec<(&'static str, Option<String>)> {
    vec![
        ("WORK_DIR", Some(workspace.kernel_work_directory().display().to_string())),
        ("BEKERNEL_TOOLCHAIN", Some(toolchain.display().to_string())),
        ("RUST_KERNEL_PACKAGE", Some(workspace.settings.emulator.kernel_package.clone())),
        ("KERNEL_FEATURES", counters.then(|| COUNTERS_FEATURE.to_owned())),
    ]
}

pub fn build(workspace: &Workspace, counters: bool) -> Result<Built, XtaskError> {
    let cache = StateCache::open(&workspace.settings.image.cache)?;
    let key = kernel_toolchain::key(&workspace.root)?;
    let toolchain = kernel_toolchain::prepare(&cache, &key)?;
    process::build_script(workspace, &environment(workspace, &toolchain, counters), &[BUILD_ALL])?;
    kernel_jobs::bundle_kernel(workspace)?;
    kernel_toolchain::mark_entry_used(&cache, &key)?;
    let bundle = workspace.built_bundle();
    let bytes = fs::read(&bundle).map_err(XtaskError::io(&bundle))?;
    let abi = read_abi(&bytes)?;
    Ok(Built { bundle, bytes, abi })
}

pub fn build_counting(workspace: &Workspace, out: &mut impl Write) -> Result<(), XtaskError> {
    let built = build(workspace, true)?;
    let counting = workspace.counting_bundle();
    crate::files::copy_file(&built.bundle, &counting)?;
    writeln!(out, "kernel file with {COUNTERS_FEATURE}: {}", counting.display())?;
    writeln!(out, "sha256 {}", built.sha256())?;
    Ok(())
}

pub fn report(built: &Built, out: &mut impl Write) -> Result<(), XtaskError> {
    writeln!(out, "kernel: {}", built.bundle.display())?;
    writeln!(out, "sha256 {}", built.sha256())?;
    writeln!(out, "size {} bytes", built.bytes.len())?;
    writeln!(out, "imports {}", built.abi.imports.len())?;
    writeln!(out, "exports {}", built.abi.exports.len())?;
    Ok(())
}

fn difference_summary(committed: &[u8], rebuilt: &[u8]) -> String {
    let differing = committed.iter().zip(rebuilt).filter(|(left, right)| left != right).count();
    let first = committed.iter().zip(rebuilt).position(|(left, right)| left != right);
    let sample = |bytes: &[u8]| -> String {
        let start = first.unwrap_or(0).min(bytes.len());
        format!("{:02x?}", &bytes[start..bytes.len().min(start + FIRST_DIFFERENCE_SAMPLE)])
    };
    format!(
        "the current file has {} bytes and the rebuilt file has {} bytes, {differing} of the common bytes differ, first difference at offset {}: current {}, rebuilt {}",
        committed.len(),
        rebuilt.len(),
        first.map_or_else(|| "none".to_owned(), |offset| offset.to_string()),
        sample(committed),
        sample(rebuilt),
    )
}

pub fn verify(workspace: &Workspace, built: &Built, out: &mut impl Write) -> Result<(), XtaskError> {
    let committed_path = workspace.committed_bundle();
    let committed = fs::read(&committed_path).map_err(XtaskError::io(&committed_path))?;
    if committed != built.bytes {
        return Err(XtaskError::KernelDiffers(difference_summary(&committed, &built.bytes)));
    }
    writeln!(out, "identical to {}", workspace.settings.kernel.bundle)?;
    Ok(())
}

fn abi_differences(abi_file: &Path, abi: &KernelAbi) -> Result<Vec<String>, XtaskError> {
    let document = fs::read_to_string(abi_file).map_err(XtaskError::io(abi_file))?;
    let differences = KernelAbi::from_json(&document)?.differences_to(abi)?;
    Ok(differences.iter().map(ToString::to_string).collect())
}

pub fn check_abis(workspace: &Workspace, built: &Built, out: &mut impl Write) -> Result<(), XtaskError> {
    host::generate(workspace)?;
    let smp_path = workspace.built_smp_kernel();
    kernel_jobs::derive_smp_kernel(&built.bundle, &smp_path)?;
    let smp = read_abi(&fs::read(&smp_path).map_err(XtaskError::io(&smp_path))?)?;
    let kernels = workspace.kernels();
    let mut changed = Vec::new();
    for (kernel, abi) in kernels.iter().zip([&built.abi, &smp]) {
        let differences = abi_differences(&kernel.abi, abi)?;
        writeln!(
            out,
            "{}: {} imports, {} exports, {} differences from {}",
            kernel.name,
            abi.imports.len(),
            abi.exports.len(),
            differences.len(),
            kernel.abi.display()
        )?;
        changed.extend(differences);
    }
    if changed.is_empty() { Ok(()) } else { Err(XtaskError::AbiChanged(changed.join("\n"))) }
}

pub fn record(workspace: &Workspace, built: &Built, out: &mut impl Write) -> Result<(), XtaskError> {
    let committed = workspace.committed_bundle();
    crate::files::copy_file(&built.bundle, &committed)?;
    host::generate(workspace)?;
    let smp = fs::read(workspace.smp_kernel()).map_err(XtaskError::io(&workspace.smp_kernel()))?;
    let build_id = kernel_build_id(&built.bytes).ok_or(XtaskError::NoBuildId)?;
    let mut kernel = inputs::compute(workspace, &build_id)?;
    kernel.sha256 = Sha256Hex::try_from(built.sha256())?;
    kernel.smp_sha256 = Sha256Hex::try_from(sha256_hex(&smp))?;
    let pins = Pins { kernel, image: workspace.pins.image.clone() };
    pins.store(&workspace.pins_file())?;
    writeln!(out, "recorded {} with sha256 {} in {PINS_FILE}", committed.display(), pins.kernel.sha256)?;
    writeln!(out, "the SHA-256 checksum of the SMP kernel is {}", pins.kernel.smp_sha256)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summarises_where_two_bundles_start_to_differ() {
        let summary = difference_summary(&[1, 2, 3, 4], &[1, 2, 9, 4, 5]);
        assert!(
            summary.contains(
                "the current file has 4 bytes and the rebuilt file has 5 bytes, 1 of the common bytes differ"
            ),
            "{summary}"
        );
        assert!(summary.contains("first difference at offset 2"), "{summary}");
    }

    #[test]
    fn summarises_a_pure_length_difference() {
        let summary = difference_summary(&[1, 2], &[1, 2, 3]);
        assert!(summary.contains("0 of the common bytes differ"), "{summary}");
        assert!(summary.contains("first difference at offset none"), "{summary}");
    }
}
