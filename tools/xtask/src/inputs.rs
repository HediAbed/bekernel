use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use build_record::{KernelPins, RelativePath, Sha256Hex, sha256_hex};
use kernel_abi::custom_sections;

use crate::bundle::kernel_build_id;
use crate::workspace::Workspace;
use kernel_abi::{DATADISK_SECTION, INITRD_SECTION};

use crate::{XtaskError, files};

const CRATE_MANIFEST: &str = "Cargo.toml";
const CRATE_BUILD_SCRIPT: &str = "build.rs";
const CRATE_SOURCE_DIRECTORY: &str = "src";
const LAYOUT_DATA: &str = "emulator/state/layout.toml";

fn read_bytes(path: &Path) -> Result<Vec<u8>, XtaskError> {
    fs::read(path).map_err(XtaskError::io(path))
}

pub fn file_sha256(path: &Path) -> Result<Sha256Hex, XtaskError> {
    Ok(Sha256Hex::try_from(sha256_hex(&read_bytes(path)?))?)
}

pub fn manifest_sha256(root: &Path, files: &[PathBuf]) -> Result<Sha256Hex, XtaskError> {
    let mut entries = Vec::with_capacity(files.len());
    for file in files {
        let digest = sha256_hex(&read_bytes(&root.join(file))?);
        entries.push(format!("{}\t{digest}\n", file.display()));
    }
    entries.sort();
    Ok(Sha256Hex::try_from(sha256_hex(entries.concat().as_bytes()))?)
}

fn relative_to(root: &Path, files: Vec<PathBuf>) -> Vec<PathBuf> {
    files.into_iter().map(|file| file.strip_prefix(root).map_or(file.clone(), Path::to_path_buf)).collect()
}

fn crate_files(workspace: &Workspace, package: &str) -> Result<Vec<PathBuf>, XtaskError> {
    let directory = workspace.package_directory(package)?;
    let mut found = files::files_below(&directory.join(CRATE_SOURCE_DIRECTORY))?;
    found.push(directory.join(CRATE_MANIFEST));
    let build_script = directory.join(CRATE_BUILD_SCRIPT);
    if build_script.is_file() {
        found.push(build_script);
    }
    Ok(relative_to(&workspace.root, found))
}

fn emulator_crate_files(workspace: &Workspace) -> Result<Vec<PathBuf>, XtaskError> {
    let mut found = Vec::new();
    for package in &workspace.settings.emulator.packages {
        found.extend(crate_files(workspace, package)?);
    }
    found.push(PathBuf::from(LAYOUT_DATA));
    Ok(found)
}

fn source_files(workspace: &Workspace, source: &RelativePath) -> Result<Vec<PathBuf>, XtaskError> {
    let path = workspace.root.join(source.as_str());
    if path.is_dir() { files::files_below(&path) } else { Ok(vec![path]) }
}

fn source_hashes(workspace: &Workspace) -> Result<BTreeMap<String, Sha256Hex>, XtaskError> {
    let mut hashes = BTreeMap::new();
    for source in &workspace.settings.kernel.sources {
        for file in source_files(workspace, source)? {
            let name = file.strip_prefix(&workspace.root).unwrap_or(&file).display().to_string();
            hashes.insert(name, file_sha256(&file)?);
        }
    }
    Ok(hashes)
}

pub fn compute(workspace: &Workspace, build_id: &str) -> Result<KernelPins, XtaskError> {
    let recorded = &workspace.pins.kernel;
    Ok(KernelPins {
        build_id: build_id.to_owned(),
        sha256: recorded.sha256.clone(),
        smp_sha256: recorded.smp_sha256.clone(),
        emulator_sources_sha256: manifest_sha256(&workspace.root, &emulator_crate_files(workspace)?)?,
        sources: source_hashes(workspace)?,
    })
}

fn section_problems(workspace: &Workspace, bundle: &[u8]) -> Result<Vec<String>, XtaskError> {
    let sections = custom_sections(bundle)?;
    let kernel = &workspace.settings.kernel;
    let expected = [(INITRD_SECTION, &kernel.initramfs), (DATADISK_SECTION, &kernel.datadisk)];
    let mut problems = Vec::new();
    for (name, part) in expected {
        let wanted = file_sha256(&workspace.root.join(part.as_str()))?;
        match sections.iter().find(|section| section.name == name) {
            Some(section) if sha256_hex(section.data) == wanted.as_str() => {}
            Some(section) => problems.push(format!(
                "the SHA-256 checksum of the section {name} is {}, but the checksum of {part} is {wanted}",
                sha256_hex(section.data)
            )),
            None => problems.push(format!("the kernel file does not contain the section {name}")),
        }
    }
    Ok(problems)
}

fn committed_bundle(workspace: &Workspace) -> Result<Vec<u8>, XtaskError> {
    read_bytes(&workspace.committed_bundle())
}

pub fn problems(workspace: &Workspace) -> Result<Vec<String>, XtaskError> {
    let recorded = &workspace.pins.kernel;
    let bundle = committed_bundle(workspace)?;
    let mut problems = recorded.differences_to(&compute(workspace, &recorded.build_id)?);
    problems.extend(section_problems(workspace, &bundle)?);
    Ok(problems)
}

pub fn build_id_problems(workspace: &Workspace) -> Result<Vec<String>, XtaskError> {
    let recorded = &workspace.pins.kernel.build_id;
    Ok(match kernel_build_id(&committed_bundle(workspace)?) {
        Some(id) if &id == recorded => Vec::new(),
        Some(id) => vec![format!("the build ID in the kernel banner is {id}, expected {recorded}")],
        None => vec!["the kernel banner does not contain a build ID".to_owned()],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_a_file_set_without_regard_to_the_order_it_was_listed_in() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("a.rs"), "a").unwrap();
        fs::write(root.path().join("b.rs"), "b").unwrap();
        let forward = manifest_sha256(root.path(), &[PathBuf::from("a.rs"), PathBuf::from("b.rs")]).unwrap();
        let backward = manifest_sha256(root.path(), &[PathBuf::from("b.rs"), PathBuf::from("a.rs")]).unwrap();
        assert_eq!(forward, backward);
    }

    #[test]
    fn changes_the_hash_when_a_file_changes_or_moves() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("a.rs"), "a").unwrap();
        fs::write(root.path().join("b.rs"), "a").unwrap();
        let original = manifest_sha256(root.path(), &[PathBuf::from("a.rs")]).unwrap();
        let moved = manifest_sha256(root.path(), &[PathBuf::from("b.rs")]).unwrap();
        assert_ne!(original, moved);
        fs::write(root.path().join("a.rs"), "changed").unwrap();
        assert_ne!(original, manifest_sha256(root.path(), &[PathBuf::from("a.rs")]).unwrap());
    }
}
