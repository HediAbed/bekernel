use serde::{Deserialize, Serialize};

pub const MANIFEST_FILE: &str = "layers.json";
const MANIFEST_INDENT: &[u8] = b"\t";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LayerEntry {
    pub name: String,
    pub id: String,
    pub file: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct LayerManifest {
    pub layers: Vec<LayerEntry>,
}

impl LayerManifest {
    pub fn to_text(&self) -> Result<String, serde_json::Error> {
        let mut text = Vec::new();
        let formatter = serde_json::ser::PrettyFormatter::with_indent(MANIFEST_INDENT);
        let mut serializer = serde_json::Serializer::with_formatter(&mut text, formatter);
        self.serialize(&mut serializer)?;
        text.push(b'\n');
        String::from_utf8(text).map_err(serde::ser::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_tab_indented_json_with_a_final_newline_that_reads_back() {
        let entry = LayerEntry {
            name: "base".to_owned(),
            id: "base-1".to_owned(),
            file: "base.erofs".to_owned(),
            size: 7,
            sha256: "ab".to_owned(),
        };
        let text = LayerManifest { layers: vec![entry] }.to_text().unwrap();
        assert!(text.starts_with("{\n\t\"layers\": [\n\t\t{\n\t\t\t\"name\": \"base\","), "{text}");
        assert!(text.ends_with("}\n"));
        let read: LayerManifest = serde_json::from_str(&text).unwrap();
        assert_eq!(read.layers[0].size, 7);
    }
}
