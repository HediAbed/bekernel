use std::fs;
use std::path::{Path, PathBuf};

use build_record::{LayerEntry, LayerManifest, MANIFEST_FILE, sha256_hex};

use super::environment::xtask_binary;
use super::failure::Outcome;
use super::process::{TOOL_DEADLINE, run_tool};
use super::tar::{Entry, tar_of};

const MARKER_DIRECTORY: &str = "usr/lib/kw-layers";
const LAYER_FILE_SUFFIX: &str = "erofs";
const LAYER_ID_HASH_LENGTH: usize = 16;
const PACK_COMMAND: &str = "pack-layer";

fn with_marker(name: &str, entries: Vec<Entry>) -> Vec<Entry> {
    let mut all: Vec<Entry> =
        ["usr", "usr/lib", MARKER_DIRECTORY].into_iter().map(Entry::directory).collect();
    all.push(Entry::empty_file(&format!("{MARKER_DIRECTORY}/{name}")));
    all.extend(entries);
    all
}

pub fn pack_test_layer(
    tools: &Path,
    directory: &Path,
    name: &str,
    entries: Vec<Entry>,
) -> Outcome<LayerEntry> {
    fs::create_dir_all(directory)?;
    let tar = tar_of(&with_marker(name, entries));
    let digest = sha256_hex(&tar);
    let id = format!("{name}-{}", &digest[..LAYER_ID_HASH_LENGTH]);
    let file = format!("{id}.{LAYER_FILE_SUFFIX}");
    let archive = format!("{id}.tar");
    fs::write(directory.join(&archive), &tar)?;
    let (archive_name, file_name, digest_name) =
        (PathBuf::from(&archive), PathBuf::from(&file), PathBuf::from(&digest));
    run_tool(
        &xtask_binary()?,
        &[Path::new(PACK_COMMAND), tools, directory, &archive_name, &file_name, &digest_name],
        TOOL_DEADLINE,
    )?;
    fs::remove_file(directory.join(&archive))?;
    let path = directory.join(&file);
    Ok(LayerEntry {
        name: name.to_owned(),
        id,
        file,
        size: fs::metadata(&path)?.len(),
        sha256: sha256_hex(&fs::read(&path)?),
    })
}

pub fn write_manifest(directory: &Path, layers: Vec<LayerEntry>) -> Outcome {
    let temporary = directory.join(format!("{MANIFEST_FILE}.tmp"));
    fs::write(&temporary, LayerManifest { layers }.to_text()?)?;
    fs::rename(&temporary, directory.join(MANIFEST_FILE))?;
    Ok(())
}

pub fn read_manifest(directory: &Path) -> Outcome<LayerManifest> {
    Ok(serde_json::from_slice(&fs::read(directory.join(MANIFEST_FILE))?)?)
}
