use std::fs;
use std::path::{Path, PathBuf};

use build_record::MANIFEST_FILE;
use host_core::{LayerManifestError, parse_layer_manifest};

#[derive(Debug, thiserror::Error)]
pub enum LayerError {
    #[error("cannot read {path}: {source}")]
    Read { path: PathBuf, source: std::io::Error },
    #[error(transparent)]
    Invalid(#[from] LayerManifestError),
}

pub fn layer_files(directory: &Path) -> Result<Vec<PathBuf>, LayerError> {
    let manifest = directory.join(MANIFEST_FILE);
    let text = fs::read_to_string(&manifest).map_err(|source| LayerError::Read { path: manifest, source })?;
    Ok(parse_layer_manifest(&text)?.into_iter().map(|entry| directory.join(entry.file)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn manifest(file: &str) -> String {
        format!(
            r#"{{"layers":[{{"name":"base","id":"base-1","file":"{file}","size":10,"sha256":"{SHA}"}}]}}"#
        )
    }

    #[test]
    fn the_layer_files_are_resolved_beside_the_manifest() {
        let directory = tempfile::tempdir().unwrap();
        fs::write(directory.path().join(MANIFEST_FILE), manifest("a.erofs")).unwrap();
        assert_eq!(layer_files(directory.path()).unwrap(), [directory.path().join("a.erofs")]);
        assert!(matches!(layer_files(&directory.path().join("missing")), Err(LayerError::Read { .. })));
    }

    #[test]
    fn a_manifest_that_is_not_valid_is_refused_with_its_reason() {
        let directory = tempfile::tempdir().unwrap();
        fs::write(directory.path().join(MANIFEST_FILE), manifest("../a.erofs")).unwrap();
        let error = layer_files(directory.path()).unwrap_err();
        assert!(error.to_string().contains("no valid file"), "{error}");
    }
}
