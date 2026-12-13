use build_record::{LayerEntry, LayerManifest, Sha256Hex};

pub const MAX_LAYERS: usize = 15;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("the layer manifest is not valid: {0}")]
pub struct LayerManifestError(String);

fn is_name(text: &str) -> bool {
    let mut characters = text.chars();
    characters.next().is_some_and(|first| first.is_ascii_lowercase())
        && characters
            .all(|character| character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-')
}

fn is_id(text: &str) -> bool {
    let mut characters = text.chars();
    characters.next().is_some_and(|first| first.is_ascii_lowercase())
        && characters.all(|character| {
            character.is_ascii_lowercase()
                || character.is_ascii_digit()
                || character == '.'
                || character == '-'
        })
}

fn is_file(text: &str) -> bool {
    let mut characters = text.chars();
    characters.next().is_some_and(|first| first.is_ascii_alphanumeric())
        && characters.all(|character| {
            character.is_ascii_alphanumeric() || character == '.' || character == '_' || character == '-'
        })
}

fn check_entry(position: usize, entry: &LayerEntry) -> Result<(), LayerManifestError> {
    let invalid = |field: &str| LayerManifestError(format!("layer {position} has no valid {field}"));
    if !is_name(&entry.name) {
        return Err(invalid("name"));
    }
    if !is_id(&entry.id) {
        return Err(invalid("id"));
    }
    if !is_file(&entry.file) {
        return Err(invalid("file"));
    }
    if entry.size == 0 {
        return Err(invalid("size"));
    }
    if Sha256Hex::try_from(entry.sha256.clone()).is_err() {
        return Err(invalid("sha256"));
    }
    Ok(())
}

fn distinct(
    entries: &[LayerEntry],
    field: &str,
    value: impl Fn(&LayerEntry) -> &str,
) -> Result<(), LayerManifestError> {
    let mut seen: Vec<&str> = entries.iter().map(&value).collect();
    seen.sort_unstable();
    seen.dedup();
    if seen.len() == entries.len() {
        Ok(())
    } else {
        Err(LayerManifestError(format!("two layers have the same {field}")))
    }
}

pub fn parse_layer_manifest(text: &str) -> Result<Vec<LayerEntry>, LayerManifestError> {
    let manifest: LayerManifest =
        serde_json::from_str(text).map_err(|source| LayerManifestError(source.to_string()))?;
    let entries = manifest.layers;
    if entries.is_empty() || entries.len() > MAX_LAYERS {
        return Err(LayerManifestError(format!(
            "it lists {} layers, between 1 and {MAX_LAYERS} are allowed",
            entries.len()
        )));
    }
    for (position, entry) in entries.iter().enumerate() {
        check_entry(position, entry)?;
    }
    distinct(&entries, "name", |entry| &entry.name)?;
    distinct(&entries, "id", |entry| &entry.id)?;
    distinct(&entries, "file", |entry| &entry.file)?;
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn entry(name: &str, file: &str) -> String {
        format!(r#"{{"name":"{name}","id":"{name}-1","file":"{file}","size":10,"sha256":"{SHA}"}}"#)
    }

    fn manifest(entries: &[String]) -> String {
        format!(r#"{{"layers":[{}]}}"#, entries.join(","))
    }

    #[test]
    fn lists_the_layer_files_in_manifest_order() {
        let text = manifest(&[entry("base", "a.erofs"), entry("desktop", "b.erofs")]);
        let files: Vec<String> =
            parse_layer_manifest(&text).unwrap().into_iter().map(|layer| layer.file).collect();
        assert_eq!(files, ["a.erofs", "b.erofs"]);
    }

    #[test]
    fn refuses_a_file_name_that_leaves_the_directory() {
        let error = parse_layer_manifest(&manifest(&[entry("base", "../a.erofs")])).unwrap_err();
        assert!(error.to_string().contains("no valid file"), "{error}");
    }

    #[test]
    fn refuses_two_layers_with_the_same_file() {
        let error = parse_layer_manifest(&manifest(&[entry("base", "a.erofs"), entry("more", "a.erofs")]))
            .unwrap_err();
        assert!(error.to_string().contains("same file"), "{error}");
    }

    #[test]
    fn refuses_an_empty_manifest_and_one_with_too_many_layers() {
        assert!(parse_layer_manifest(&manifest(&[])).is_err());
        let many: Vec<String> =
            (0..=MAX_LAYERS).map(|index| entry(&format!("l{index}"), &format!("f{index}"))).collect();
        assert!(parse_layer_manifest(&manifest(&many)).is_err());
    }

    #[test]
    fn refuses_a_name_an_id_a_size_or_a_digest_that_is_not_valid() {
        let with = |field: &str, value: &str| {
            let text = entry("base", "a.erofs")
                .replace(&format!("\"{field}\":"), &format!("\"{field}\":\"{value}\",\"x\":"));
            manifest(&[text])
        };
        for (field, value, expected) in
            [("name", "Upper", "name"), ("id", "-x", "id"), ("sha256", "abc", "sha256")]
        {
            let error = parse_layer_manifest(&with(field, value)).unwrap_err();
            assert!(error.to_string().contains(expected), "{field}: {error}");
        }
        let empty_size = manifest(&[entry("base", "a.erofs").replace("\"size\":10", "\"size\":0")]);
        assert!(parse_layer_manifest(&empty_size).unwrap_err().to_string().contains("size"));
    }
}
