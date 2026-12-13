use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use build_record::{ImagePins, LayerEntry, LayerManifest, LayerPin, MANIFEST_FILE, Sha256Hex, sha256_hex};

use crate::XtaskError;
use crate::steps::Problems;

const SUPERBLOCK_UUID_OFFSET: u64 = 1072;
const UUID_BYTES: usize = 16;
const LAYER_FILE_SUFFIX: &str = "erofs";

pub fn read(directory: &Path) -> Result<LayerManifest, XtaskError> {
    let path = directory.join(MANIFEST_FILE);
    let text = fs::read_to_string(&path).map_err(XtaskError::io(&path))?;
    serde_json::from_str(&text).map_err(XtaskError::LayerManifest)
}

pub fn write(directory: &Path, layers: Vec<LayerEntry>) -> Result<(), XtaskError> {
    let text = LayerManifest { layers }.to_text().map_err(XtaskError::LayerManifest)?;
    let path = directory.join(MANIFEST_FILE);
    fs::write(&path, text).map_err(XtaskError::io(&path))
}

pub fn content_addressed(layer: &LayerEntry, suffix: &str) -> LayerEntry {
    LayerEntry { file: format!("{}.{suffix}", layer.sha256), ..layer.clone() }
}

pub fn superblock_identity(file: &Path) -> Result<String, XtaskError> {
    let mut uuid = [0_u8; UUID_BYTES];
    let mut image = File::open(file).map_err(XtaskError::io(file))?;
    image.seek(SeekFrom::Start(SUPERBLOCK_UUID_OFFSET)).map_err(XtaskError::io(file))?;
    image.read_exact(&mut uuid).map_err(XtaskError::io(file))?;
    Ok(format!("{:032x}", u128::from_be_bytes(uuid)))
}

pub fn bottom_identity(directory: &Path) -> Result<String, XtaskError> {
    let manifest = read(directory)?;
    let bottom = manifest.layers.first().ok_or(XtaskError::LayerManifestEmpty)?;
    superblock_identity(&directory.join(&bottom.file))
}

pub fn pins_of(manifest: &LayerManifest) -> Result<ImagePins, XtaskError> {
    let layers = manifest
        .layers
        .iter()
        .map(|layer| {
            Ok(LayerPin {
                name: layer.name.clone(),
                id: layer.id.clone(),
                size: layer.size,
                sha256: Sha256Hex::try_from(layer.sha256.clone())?,
            })
        })
        .collect::<Result<_, XtaskError>>()?;
    Ok(ImagePins { layers })
}

fn listing_problems(manifest: &LayerManifest, pins: &ImagePins) -> Problems {
    let listed: Vec<(&str, &str)> =
        manifest.layers.iter().map(|layer| (layer.name.as_str(), layer.id.as_str())).collect();
    let pinned: Vec<(&str, &str)> =
        pins.layers.iter().map(|layer| (layer.name.as_str(), layer.id.as_str())).collect();
    if listed == pinned {
        return Vec::new();
    }
    vec![format!("the layer manifest contains {listed:?}, expected {pinned:?}")]
}

fn file_problems(directory: &Path, layer: &LayerPin, file: &str) -> Result<Problems, XtaskError> {
    let path = directory.join(file);
    let bytes = fs::read(&path).map_err(XtaskError::io(&path))?;
    let mut problems = Vec::new();
    let address = format!("{}.{LAYER_FILE_SUFFIX}", layer.sha256);
    if file != address {
        problems.push(format!("the file name of the layer {} is {file}, expected {address}", layer.name));
    }
    if bytes.len() as u64 != layer.size {
        problems.push(format!(
            "the size of {} is {} bytes, expected {}",
            path.display(),
            bytes.len(),
            layer.size
        ));
    }
    let actual = sha256_hex(&bytes);
    if actual != layer.sha256.as_str() {
        problems.push(format!(
            "the SHA-256 checksum of {} is {actual}, expected {}",
            path.display(),
            layer.sha256
        ));
    }
    Ok(problems)
}

pub fn problems(directory: &Path, pins: &ImagePins) -> Result<Problems, XtaskError> {
    let manifest = read(directory)?;
    let mut problems = listing_problems(&manifest, pins);
    if !problems.is_empty() {
        return Ok(problems);
    }
    for (layer, entry) in pins.layers.iter().zip(&manifest.layers) {
        problems.extend(file_problems(directory, layer, &entry.file)?);
    }
    Ok(problems)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAYER: &[u8] = b"layer bytes";

    fn write_layer(directory: &Path, bytes: &[u8]) -> (LayerManifest, ImagePins) {
        let address = format!("{}.erofs", sha256_hex(LAYER));
        fs::write(directory.join(&address), bytes).unwrap();
        let document = format!(
            r#"{{"layers":[{{"name":"base","id":"base-1","file":"{address}","size":{},"sha256":"{}"}}]}}"#,
            LAYER.len(),
            sha256_hex(LAYER)
        );
        fs::write(directory.join(MANIFEST_FILE), document).unwrap();
        let manifest = read(directory).unwrap();
        let pins = pins_of(&manifest).unwrap();
        (manifest, pins)
    }

    #[test]
    fn reads_the_manifest_into_pins_in_the_same_order() {
        let directory = tempfile::tempdir().unwrap();
        let (manifest, pins) = write_layer(directory.path(), LAYER);
        assert_eq!(manifest.layers[0].file, format!("{}.erofs", sha256_hex(LAYER)));
        assert_eq!((pins.layers[0].name.as_str(), pins.layers[0].size), ("base", LAYER.len() as u64));
    }

    #[test]
    fn layers_that_match_their_pins_have_no_problems() {
        let directory = tempfile::tempdir().unwrap();
        let (_, pins) = write_layer(directory.path(), LAYER);
        assert_eq!(problems(directory.path(), &pins).unwrap(), Problems::new());
    }

    #[test]
    fn a_layer_file_that_changed_since_it_was_pinned_is_named_with_both_hashes() {
        let directory = tempfile::tempdir().unwrap();
        let (_, pins) = write_layer(directory.path(), LAYER);
        fs::write(directory.path().join(format!("{}.erofs", sha256_hex(LAYER))), b"layer bytez").unwrap();
        let found = problems(directory.path(), &pins).unwrap();
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("SHA-256"), "{found:?}");
    }

    #[test]
    fn a_layer_that_is_not_fetched_under_its_own_hash_is_a_problem() {
        let directory = tempfile::tempdir().unwrap();
        let (_, pins) = write_layer(directory.path(), LAYER);
        let address = format!("{}.erofs", sha256_hex(LAYER));
        fs::rename(directory.path().join(&address), directory.path().join("base-1.erofs")).unwrap();
        let document = fs::read_to_string(directory.path().join(MANIFEST_FILE)).unwrap();
        fs::write(directory.path().join(MANIFEST_FILE), document.replace(&address, "base-1.erofs")).unwrap();
        let found = problems(directory.path(), &pins).unwrap();
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("file name"), "{found:?}");
    }

    #[test]
    fn another_set_of_layers_than_the_pinned_one_is_one_problem() {
        let directory = tempfile::tempdir().unwrap();
        let (_, mut pins) = write_layer(directory.path(), LAYER);
        pins.layers[0].id = "base-2".to_owned();
        let found = problems(directory.path(), &pins).unwrap();
        assert_eq!(found.len(), 1);
        assert!(found[0].contains("base-2"), "{found:?}");
    }

    fn same_key_entry(sha256: &str) -> LayerEntry {
        LayerEntry {
            name: "desktop".to_owned(),
            id: "desktop-5b7d93ec6bf9067b".to_owned(),
            file: "layer-desktop-5b7d93ec6bf9067b.erofs".to_owned(),
            size: 1,
            sha256: sha256.to_owned(),
        }
    }

    #[test]
    fn two_builds_of_one_key_with_different_bytes_are_fetched_from_different_addresses() {
        let first = content_addressed(&same_key_entry(&"a".repeat(64)), "erofs");
        let second = content_addressed(&same_key_entry(&"b".repeat(64)), "erofs");
        assert_eq!(first.id, second.id);
        assert_ne!(first.file, second.file);
        assert_eq!(first.file, format!("{}.erofs", "a".repeat(64)));
    }

    #[test]
    fn the_same_bytes_keep_one_address_whatever_the_key() {
        let hash = "c".repeat(64);
        let other = LayerEntry { id: "other".to_owned(), ..same_key_entry(&hash) };
        assert_eq!(
            content_addressed(&same_key_entry(&hash), "erofs").file,
            content_addressed(&other, "erofs").file
        );
    }

    #[test]
    fn writes_the_manifest_the_host_reads_with_tab_indentation() {
        let directory = tempfile::tempdir().unwrap();
        write(directory.path(), vec![same_key_entry(&"a".repeat(64))]).unwrap();
        let text = fs::read_to_string(directory.path().join(MANIFEST_FILE)).unwrap();
        assert!(text.starts_with("{\n\t\"layers\": [\n\t\t{\n\t\t\t\"name\": \"desktop\",\n"), "{text}");
        assert!(text.ends_with("}\n"));
        assert_eq!(read(directory.path()).unwrap().layers[0].id, "desktop-5b7d93ec6bf9067b");
    }

    #[test]
    fn refuses_a_manifest_that_is_not_json() {
        let directory = tempfile::tempdir().unwrap();
        fs::write(directory.path().join(MANIFEST_FILE), "not json").unwrap();
        assert!(matches!(read(directory.path()), Err(XtaskError::LayerManifest(_))));
    }

    #[test]
    fn reads_the_identity_the_guest_reports_from_the_superblock() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("layer.erofs");
        let mut bytes = vec![0_u8; 2048];
        bytes[1072..1088].copy_from_slice(&[0xab; 16]);
        fs::write(&file, bytes).unwrap();
        assert_eq!(superblock_identity(&file).unwrap(), "ab".repeat(16));
    }
}
