#![allow(clippy::print_stdout)]

use std::env;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const FAMILIES: &str = "src/families";
const SHARED: &str = "src/shared";
const RUST_EXTENSION: &str = "rs";
const MODULE_FILE: &str = "mod.rs";

fn entries(directory: &Path) -> io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(directory)? {
        found.push(entry?.path());
    }
    found.sort();
    Ok(found)
}

fn name_of(path: &Path) -> io::Result<String> {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .ok_or_else(|| io::Error::other(format!("{} has no file name", path.display())))
}

fn required_directory(variable: &str) -> io::Result<PathBuf> {
    env::var_os(variable).map(PathBuf::from).ok_or_else(|| io::Error::other(format!("{variable} is not set")))
}

fn families_source(root: &Path) -> io::Result<String> {
    let mut modules = String::new();
    let mut table = String::new();
    let mut dispatch = String::new();
    for path in entries(&root.join(FAMILIES))? {
        let module = path.join(MODULE_FILE);
        if !module.is_file() {
            continue;
        }
        let name = name_of(&path)?;
        let _ = writeln!(modules, "#[path = {:?}]\npub mod {name};", module.display().to_string());
        let _ = writeln!(
            table,
            "    Family {{ name: {name:?}, groups: {name}::GROUPS, patterns: {name}::PATTERNS, profile: {name}::PROFILE }},"
        );
        let _ = writeln!(
            dispatch,
            "    if handles({name}::GROUPS, group) {{\n        let result = {name}::exec(cx, group, word);\n        return retire(cx, result);\n    }}"
        );
    }
    Ok(format!(
        "{modules}\npub const ALL: &[Family] = &[\n{table}];\n\n#[expect(clippy::inline_always)]\n#[inline(always)]\npub(crate) fn exec_group<M: Memory, R: Outcome>(\n    group: Group,\n    cx: &mut Context<'_, M>,\n    word: u32,\n) -> R {{\n{dispatch}    R::unported(group)\n}}\n"
    ))
}

fn shared_source(root: &Path) -> io::Result<String> {
    let mut modules = String::new();
    for path in entries(&root.join(SHARED))? {
        if path.extension().is_some_and(|extension| extension == RUST_EXTENSION) {
            let name = name_of(&path)?;
            let _ = writeln!(modules, "#[path = {:?}]\npub mod {name};", path.display().to_string());
        }
    }
    Ok(modules)
}

fn main() -> io::Result<()> {
    let root = required_directory("CARGO_MANIFEST_DIR")?;
    let out = required_directory("OUT_DIR")?;
    fs::write(out.join("families.rs"), families_source(&root)?)?;
    fs::write(out.join("shared.rs"), shared_source(&root)?)?;
    println!("cargo::rerun-if-changed={FAMILIES}");
    println!("cargo::rerun-if-changed={SHARED}");
    Ok(())
}
