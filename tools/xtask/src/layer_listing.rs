use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::tree_merge::{self, LayerListing, MergedListing};
use crate::workspace::Workspace;
use crate::{XtaskError, erofs_tools, host, layer_manifest, process};

const FAKEROOT: &str = "fakeroot";
const FAKEROOT_SEPARATOR: &str = "--";
const SHELL: &str = "sh";
const EXTRACT_SCRIPT: &str = "extract-layer.sh";
const FSCK_PROGRAM: &str = "fsck.erofs";
const ENTRIES_FILE: &str = "entries";
const HASHES_FILE: &str = "hashes";
const DEVICES_FILE: &str = "devices";
const OPAQUE_FILE: &str = "opaque";
const SCRATCH_PREFIX: &str = "scratch-";
const LAYER_PREFIX: &str = "layer-";
const WHITEOUT: &str = "character special file 0:0 ";
const OPAQUE_FILE_HEADER: &str = "# file: ";
const CURRENT_DIRECTORY_PREFIX: &str = "./";
const FIELD_END: char = '\0';
const EXTRACTION_DEADLINE: Duration = Duration::from_mins(30);

fn whiteouts_of(devices: &str) -> HashSet<String> {
    devices
        .split(FIELD_END)
        .filter_map(|field| field.strip_prefix(WHITEOUT))
        .map(ToString::to_string)
        .collect()
}

fn opaque_directories_of(listing: &str) -> Vec<String> {
    listing
        .lines()
        .filter_map(|line| line.strip_prefix(OPAQUE_FILE_HEADER))
        .map(|path| {
            if path.starts_with(CURRENT_DIRECTORY_PREFIX) {
                path.to_owned()
            } else {
                format!("{CURRENT_DIRECTORY_PREFIX}{path}")
            }
        })
        .collect()
}

fn read_text(directory: &Path, file: &str) -> Result<String, XtaskError> {
    let path = directory.join(file);
    fs::read(&path).map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).map_err(XtaskError::io(&path))
}

fn read_layer(directory: &Path) -> Result<LayerListing, XtaskError> {
    Ok(LayerListing {
        records: tree_merge::parse_records(&read_text(directory, ENTRIES_FILE)?)?,
        hashes: tree_merge::parse_hashes(&read_text(directory, HASHES_FILE)?),
        whiteouts: whiteouts_of(&read_text(directory, DEVICES_FILE)?),
        opaque: opaque_directories_of(&read_text(directory, OPAQUE_FILE)?),
    })
}

fn layer_files_of(source: &Path) -> Result<Vec<PathBuf>, XtaskError> {
    let absolute = std::path::absolute(source).map_err(XtaskError::io(source))?;
    if !absolute.is_dir() {
        return Ok(vec![absolute]);
    }
    Ok(layer_manifest::read(&absolute)?.layers.iter().map(|layer| absolute.join(&layer.file)).collect())
}

fn list_layer(
    workspace: &Workspace,
    erofs_tools: &Path,
    file: &Path,
    scratch: &Path,
    index: usize,
) -> Result<LayerListing, XtaskError> {
    let directory = scratch.join(format!("{LAYER_PREFIX}{index}"));
    fs::create_dir_all(&directory).map_err(XtaskError::io(&directory))?;
    let fsck = erofs_tools::command(erofs_tools, FSCK_PROGRAM);
    let script = workspace.desktop_build_script(EXTRACT_SCRIPT);
    let words = [&script, &fsck.loader, &fsck.library, &fsck.program, file, &directory];
    let words: Vec<String> = words.iter().map(|word| word.to_string_lossy().into_owned()).collect();
    let mut arguments = vec![FAKEROOT_SEPARATOR, SHELL];
    arguments.extend(words.iter().map(String::as_str));
    process::tool(&directory, FAKEROOT, &arguments, EXTRACTION_DEADLINE)?;
    read_layer(&directory)
}

fn list_source(
    workspace: &Workspace,
    erofs_tools: &Path,
    source: &Path,
    scratch: &Path,
) -> Result<MergedListing, XtaskError> {
    let mut layers = Vec::new();
    for (index, file) in layer_files_of(source)?.iter().enumerate() {
        layers.push(list_layer(workspace, erofs_tools, file, scratch, index)?);
    }
    tree_merge::merge_layers(&layers)
}

pub fn write_listings(
    workspace: &Workspace,
    erofs_tools: &Path,
    output: &Path,
    sources: &[&Path],
) -> Result<(), XtaskError> {
    host::generate(workspace)?;
    fs::create_dir_all(output).map_err(XtaskError::io(output))?;
    let scratch = output.join(format!("{SCRATCH_PREFIX}{}", std::process::id()));
    let written = sources.iter().enumerate().try_for_each(|(index, source)| {
        let listing = list_source(workspace, erofs_tools, source, &scratch)?;
        let entries = output.join(format!("{index}.{ENTRIES_FILE}"));
        fs::write(&entries, listing.entries).map_err(XtaskError::io(&entries))?;
        let hashes = output.join(format!("{index}.{HASHES_FILE}"));
        fs::write(&hashes, listing.hashes).map_err(XtaskError::io(&hashes))
    });
    if scratch.exists() {
        fs::remove_dir_all(&scratch).map_err(XtaskError::io(&scratch))?;
    }
    written
}
