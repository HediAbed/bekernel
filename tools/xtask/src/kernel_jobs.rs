use std::fs;
use std::path::Path;

use crate::XtaskError;
use crate::kernel_bundle::{self, BundleInputs};
use crate::smp_patch;
use crate::workspace::Workspace;

const PARTIAL_EXTENSION: &str = "partial";
const BYTES_PER_MIB: usize = 1_048_576;
const TENTHS_PER_UNIT: usize = 10;
const ROUNDING_DIVISOR: usize = 2;
const KERNEL_COMMAND_LINE: &str = "console=hvc0 rdinit=/init cgroup_no_v1=all";

fn read(path: &Path) -> Result<Vec<u8>, XtaskError> {
    fs::read(path).map_err(XtaskError::io(path))
}

fn mebibytes(bytes: usize) -> String {
    let tenths = (bytes * TENTHS_PER_UNIT + BYTES_PER_MIB / ROUNDING_DIVISOR) / BYTES_PER_MIB;
    format!("{}.{} MiB", tenths / TENTHS_PER_UNIT, tenths % TENTHS_PER_UNIT)
}

pub fn bundle_kernel(workspace: &Workspace) -> Result<String, XtaskError> {
    let datadisk = read(&workspace.root.join(workspace.settings.kernel.datadisk.as_str()))?;
    let (kernel, smp) = (read(&workspace.built_kernel("up"))?, read(&workspace.built_kernel("smp"))?);
    let initrd = read(&workspace.kernel_work_directory().join("initramfs.cpio"))?;
    let inputs = BundleInputs {
        kernel: &kernel,
        initrd: &initrd,
        cmdline: KERNEL_COMMAND_LINE,
        datadisk: &datadisk,
        smp: &smp,
    };
    let mut notes = Vec::new();
    let bundle = kernel_bundle::assemble(&inputs, |base, target| {
        smp_patch::make_patch(base, target, &mut |note| notes.push(note.to_owned()))
    })?;
    let output = workspace.built_bundle();
    if let Some(directory) = output.parent() {
        fs::create_dir_all(directory).map_err(XtaskError::io(directory))?;
    }
    let partial = output.with_extension(PARTIAL_EXTENSION);
    fs::write(&partial, &bundle.bytes).map_err(XtaskError::io(&partial))?;
    fs::rename(&partial, &output).map_err(XtaskError::io(&partial))?;
    Ok(format!(
        "{}bundle: {} ({}: kernel {}, SMP patch {})\n",
        notes.iter().fold(String::new(), |text, note| text + note + "\n"),
        output.display(),
        mebibytes(bundle.bytes.len()),
        mebibytes(bundle.kernel_bytes),
        mebibytes(bundle.patch_bytes)
    ))
}

pub fn derive_smp_kernel(bundle: &Path, output: &Path) -> Result<(), XtaskError> {
    let smp = kernel_image::smp_kernel_from_bundle(&read(bundle)?)?.ok_or_else(|| {
        XtaskError::KernelFormat(format!("{} does not contain an SMP kernel", bundle.display()))
    })?;
    if let Some(directory) = output.parent() {
        fs::create_dir_all(directory).map_err(XtaskError::io(directory))?;
    }
    fs::write(output, smp).map_err(XtaskError::io(output))
}
