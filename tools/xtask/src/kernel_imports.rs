use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use kernel_abi::{ItemType, KernelAbi, read_abi};

use crate::steps::Problems;
use crate::workspace::Workspace;
use crate::{XtaskError, host, process};

const SMP_IMPORT: &str = "bekernel.wasm_cpu_start";
const SECONDARY_IMPORTS: [&str; 14] = [
    "bekernel.wasm_init_flag",
    "bekernel.wasm_cpu_count",
    "bekernel.wasm_cpu_start",
    "bekernel.kw_host_jit_caps",
    "bekernel.kw_host_jit_compile",
    "bekernel.kw_host_jit_free",
    "bekernel.wasm_dump_stacktrace",
    "bekernel.wasm_stack_drop",
    "bekernel.wasm_switch_to",
    "wasi_snapshot_preview1.clock_time_get",
    "wasi_snapshot_preview1.random_get",
    "wasi_snapshot_preview1.fd_write",
    "wasi_snapshot_preview1.sched_yield",
    "wasi_snapshot_preview1.proc_exit",
];

fn function_exports(abi: &KernelAbi) -> BTreeSet<String> {
    abi.exports
        .iter()
        .filter(|export| matches!(export.item, ItemType::Function { .. }))
        .map(|export| export.name.clone())
        .collect()
}

fn required_imports(abi: &KernelAbi) -> BTreeSet<String> {
    abi.imports
        .iter()
        .filter(|import| matches!(import.item, ItemType::Function { .. }))
        .map(|import| format!("{}.{}", import.module, import.name))
        .collect()
}

fn is_served(import: &str, served: &BTreeSet<String>) -> bool {
    import.rsplit_once('.').is_some_and(|(_, name)| served.contains(name))
}

fn machine_problems(kernel: &str, required: &BTreeSet<String>, served: &BTreeSet<String>) -> Problems {
    required
        .iter()
        .filter(|import| !is_served(import, served))
        .map(|import| format!("{kernel} imports {import}, which the host does not provide"))
        .collect()
}

fn secondary_problems(kernel: &str, required: &BTreeSet<String>, served: &BTreeSet<String>) -> Problems {
    if !required.contains(SMP_IMPORT) {
        return Problems::new();
    }
    SECONDARY_IMPORTS
        .iter()
        .filter(|import| required.contains(**import) && !is_served(import, served))
        .map(|import| format!("{kernel} imports {import}, which the CPU worker does not provide"))
        .collect()
}

fn served_by(workspace: &Workspace, package: &str) -> Result<BTreeSet<String>, XtaskError> {
    let built = process::build_device(workspace, package)?;
    Ok(function_exports(&read_abi(&fs::read(&built).map_err(XtaskError::io(&built))?)?))
}

pub fn problems(workspace: &Workspace) -> Result<Problems, XtaskError> {
    let machine = served_by(workspace, host::MACHINE_PACKAGE)?;
    let cpu = served_by(workspace, host::CPU_PACKAGE)?;
    let mut found = Problems::new();
    for kernel in workspace.kernels() {
        found.extend(kernel_problems(&kernel.file, &machine, &cpu)?);
    }
    Ok(found)
}

fn kernel_problems(
    file: &Path,
    machine: &BTreeSet<String>,
    cpu: &BTreeSet<String>,
) -> Result<Problems, XtaskError> {
    let required = required_imports(&read_abi(&fs::read(file).map_err(XtaskError::io(file))?)?);
    let name = file.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let mut found = machine_problems(&name, &required, machine);
    found.extend(secondary_problems(&name, &required, cpu));
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(values: &[&str]) -> BTreeSet<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn names_every_import_the_host_does_not_provide() {
        let required = names(&["bekernel.a", "wasi.b", "bekernel.c"]);
        let found = machine_problems("k.wasm", &required, &names(&["b"]));
        assert_eq!(
            found,
            vec![
                "k.wasm imports bekernel.a, which the host does not provide".to_owned(),
                "k.wasm imports bekernel.c, which the host does not provide".to_owned(),
            ]
        );
    }

    #[test]
    fn a_kernel_without_a_second_cpu_needs_nothing_from_the_cpu_module() {
        assert_eq!(
            secondary_problems("k.wasm", &names(&["bekernel.wasm_init_flag"]), &names(&[])),
            Problems::new()
        );
    }

    #[test]
    fn a_second_cpu_must_be_served_what_it_needs_by_its_own_module() {
        let required = names(&[SMP_IMPORT, "bekernel.wasm_init_flag", "bekernel.other"]);
        let found = secondary_problems("k.wasm", &required, &names(&["wasm_cpu_start"]));
        assert_eq!(
            found,
            vec!["k.wasm imports bekernel.wasm_init_flag, which the CPU worker does not provide".to_owned()]
        );
    }
}
