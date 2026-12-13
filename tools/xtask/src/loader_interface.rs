use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use kernel_abi::read_abi;
use oxc::ast::ast::StaticMemberExpression;
use oxc::ast_visit::{Visit, walk};

use crate::script::with_program;
use crate::steps::Problems;
use crate::workspace::Workspace;
use crate::{XtaskError, bridge, files, host, loader_core, process};

const LOADER_MODULE: &str = "loader";
const LINKER_SOURCE: &str = "browser/src/abi/linking.rs";
const LITERAL_QUOTE: char = '"';
const FIRST_LITERAL_AT: usize = 1;
const LITERAL_STRIDE: usize = 2;
const LOADER_DIRECTORY: &str = "loader";
const CORE_PREFIX: &str = "js_";
const SCRIPT_EXTENSION: &str = "js";

#[derive(Debug, Default)]
struct GlueCalls {
    names: BTreeSet<String>,
}

impl<'a> Visit<'a> for GlueCalls {
    fn visit_static_member_expression(&mut self, member: &StaticMemberExpression<'a>) {
        let name = member.property.name.as_str();
        if name.starts_with(CORE_PREFIX) {
            self.names.insert(name.to_owned());
        }
        walk::walk_static_member_expression(self, member);
    }
}

fn glue_calls_of(path: &str, content: &str) -> Result<BTreeSet<String>, XtaskError> {
    with_program(path, content, |program| {
        let mut calls = GlueCalls::default();
        calls.visit_program(program);
        calls.names
    })
    .map_err(|error| XtaskError::LoaderInterface(error.to_string()))
}

fn glue_calls(directory: &Path) -> Result<BTreeSet<String>, XtaskError> {
    let mut called = BTreeSet::new();
    for file in files::files_below(directory)? {
        if file.extension().is_some_and(|extension| extension == SCRIPT_EXTENSION) {
            let content = fs::read_to_string(&file).map_err(XtaskError::io(&file))?;
            called.extend(glue_calls_of(&file.to_string_lossy(), &content)?);
        }
    }
    Ok(called)
}

fn core_functions() -> Result<BTreeSet<String>, XtaskError> {
    loader_core::exported_functions(&loader_core::module()?)
}

fn named_in_core(core: &BTreeSet<String>) -> BTreeSet<String> {
    core.iter()
        .filter(|name| loader_core::TEXT.contains(&format!("(import \"'\" \"{name}\"")))
        .cloned()
        .collect()
}

fn looked_up_by_name(source: &Path, core: &BTreeSet<String>) -> Result<BTreeSet<String>, XtaskError> {
    let path = source.join(LINKER_SOURCE);
    let text = fs::read_to_string(&path).map_err(XtaskError::io(&path))?;
    Ok(named_by_literals(&text, core))
}

fn named_by_literals(text: &str, core: &BTreeSet<String>) -> BTreeSet<String> {
    let literals: Vec<&str> =
        text.split(LITERAL_QUOTE).skip(FIRST_LITERAL_AT).step_by(LITERAL_STRIDE).collect();
    core.iter()
        .filter(|name| {
            literals.iter().any(|literal| literal.starts_with(CORE_PREFIX) && name.starts_with(literal))
        })
        .cloned()
        .collect()
}

const BRIDGED_MODULES: [(&str, &str); 2] =
    [("machine.wasm", host::MACHINE_PACKAGE), ("cpu.wasm", host::CPU_PACKAGE)];
const HOST_MODULES: [(&str, &str); 4] = [
    BRIDGED_MODULES[0],
    BRIDGED_MODULES[1],
    ("page.wasm", host::PAGE_PACKAGE),
    ("tests.wasm", host::TESTS_PACKAGE),
];

fn imported_functions(module: &[u8]) -> Result<BTreeSet<String>, XtaskError> {
    let abi = read_abi(module)?;
    Ok(abi.function_imports(LOADER_MODULE).map(|import| import.name.clone()).collect())
}

fn differences(
    imported: &[(&str, BTreeSet<String>)],
    defined: &BTreeSet<String>,
    called_by_loader: &BTreeSet<String>,
) -> Problems {
    let mut problems: Problems = Vec::new();
    for (module, names) in imported {
        problems.extend(names.difference(defined).map(|name| {
            format!("{module} imports {LOADER_MODULE}.{name}, which the loader does not define")
        }));
    }
    let used: BTreeSet<&String> = imported.iter().flat_map(|(_, names)| names).collect();
    problems.extend(
        defined
            .iter()
            .filter(|name| !used.contains(name) && !called_by_loader.contains(*name))
            .map(|name| format!("the loader defines {name}, which is not used")),
    );
    problems
}

pub fn problems(workspace: &Workspace) -> Result<Problems, XtaskError> {
    let mut modules = Vec::new();
    for (name, package) in HOST_MODULES {
        let built = process::build_device(workspace, package)?;
        modules.push((name, fs::read(&built).map_err(XtaskError::io(&built))?));
    }
    let mut imported = Vec::new();
    for (name, bytes) in &modules {
        imported.push((*name, imported_functions(bytes)?));
    }
    let source = workspace.host_source_directory();
    let defined = core_functions()?;
    let core = core_functions()?;
    let mut called = glue_calls(&source.join(LOADER_DIRECTORY))?;
    called.extend(looked_up_by_name(&source, &core)?);
    called.extend(named_in_core(&core));
    let mut found = differences(&imported, &defined, &called);
    let tables: Vec<(&str, &[u8])> = modules
        .iter()
        .filter(|(name, _)| BRIDGED_MODULES.iter().any(|(bridged, _)| bridged == name))
        .map(|(name, bytes)| (*name, bytes.as_slice()))
        .collect();
    found.extend(bridge::problems(&tables)?);
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(values: &[&str]) -> BTreeSet<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn a_core_function_the_linker_looks_up_by_a_name_prefix_is_in_use() {
        let core = names(&["js_suspend_a", "js_suspend_b", "js_other"]);
        let text = "const PREFIX: &str = \"js_suspend_\";\nconst X: &str = \"unrelated\";";
        assert_eq!(named_by_literals(text, &core), names(&["js_suspend_a", "js_suspend_b"]));
    }

    #[test]
    fn the_same_set_on_both_sides_is_no_problem() {
        let both = names(&["buffer_copy", "log_write"]);
        assert_eq!(differences(&[("machine.wasm", both.clone())], &both, &names(&[])), Problems::new());
    }

    #[test]
    fn a_function_one_module_imports_is_defined_for_somebody_even_if_the_other_never_uses_it() {
        let machine = names(&["buffer_copy", "cpu_spawn"]);
        let cpu = names(&["buffer_copy", "cpu_post_text"]);
        let defined = names(&["buffer_copy", "cpu_spawn", "cpu_post_text"]);
        assert_eq!(
            differences(&[("machine.wasm", machine), ("cpu.wasm", cpu)], &defined, &names(&[])),
            Problems::new()
        );
    }

    #[test]
    fn names_what_a_module_imports_without_a_definition_and_what_the_loader_defines_for_nobody() {
        let found = differences(
            &[("cpu.wasm", names(&["buffer_copy", "wait"]))],
            &names(&["buffer_copy", "unused"]),
            &names(&[]),
        );
        assert_eq!(
            found,
            [
                "cpu.wasm imports loader.wait, which the loader does not define",
                "the loader defines unused, which is not used"
            ]
        );
    }

    #[test]
    fn a_function_only_the_loader_script_calls_is_still_used() {
        let found = differences(&[("page.wasm", names(&[]))], &names(&["js_attach"]), &names(&["js_attach"]));
        assert_eq!(found, Problems::new());
    }

    #[test]
    fn reads_the_core_functions_a_script_calls() {
        let source = "export function start(loader) {\n\tloader.js_attach(1);\n\tloader.other(2);\n}\n";
        assert_eq!(glue_calls_of("host/loader/start.js", source).unwrap(), names(&["js_attach"]));
    }
}
