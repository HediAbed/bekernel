use crate::ImageError;
use crate::leb::ByteReader;

pub const WASM_HEADER_BYTES: usize = 8;
pub const CUSTOM_SECTION_ID: u8 = 0;
pub const CODE_SECTION_ID: u8 = 10;
const TRUNCATED_MODULE: &str = "kernel bundle: truncated module";
const TRUNCATED_SECTION: &str = "bundle: truncated section";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SectionSpan {
    pub id: u8,
    pub start: usize,
    pub payload: usize,
    pub end: usize,
}

pub fn module_sections(wasm: &[u8]) -> Result<Vec<SectionSpan>, ImageError> {
    let mut reader = ByteReader::new(wasm, TRUNCATED_MODULE, WASM_HEADER_BYTES);
    let mut sections = Vec::new();
    while reader.position() < wasm.len() {
        let start = reader.position();
        let id = reader.u8()?;
        let size = reader.uleb_usize()?;
        let payload = reader.position();
        let end = payload
            .checked_add(size)
            .filter(|end| *end <= wasm.len())
            .ok_or_else(|| ImageError::Format(TRUNCATED_MODULE.to_owned()))?;
        sections.push(SectionSpan { id, start, payload, end });
        reader.set_position(end);
    }
    Ok(sections)
}

#[derive(Debug)]
pub struct CustomSection<'a> {
    pub name: String,
    pub data: &'a [u8],
}

pub fn custom_section<'a>(wasm: &'a [u8], span: &SectionSpan) -> Result<CustomSection<'a>, ImageError> {
    let mut reader = ByteReader::new(&wasm[..span.end], TRUNCATED_SECTION, span.payload);
    let length = reader.uleb_usize()?;
    let name = String::from_utf8_lossy(reader.take(length)?).into_owned();
    Ok(CustomSection { name, data: reader.rest() })
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: [u8; 8] = [0, b'a', b's', b'm', 1, 0, 0, 0];

    fn module(sections: &[&[u8]]) -> Vec<u8> {
        let mut bytes = HEADER.to_vec();
        for section in sections {
            bytes.extend_from_slice(section);
        }
        bytes
    }

    #[test]
    fn lists_the_sections_of_a_module_with_their_extents() {
        let custom: &[u8] = &[0, 6, 3, b'a', b'b', b'c', 9, 9];
        let types: &[u8] = &[1, 1, 0];
        let wasm = module(&[types, custom]);
        let sections = module_sections(&wasm).unwrap();
        assert_eq!(
            sections,
            [
                SectionSpan { id: 1, start: 8, payload: 10, end: 11 },
                SectionSpan { id: 0, start: 11, payload: 13, end: 19 },
            ]
        );
        let named = custom_section(&wasm, &sections[1]).unwrap();
        assert_eq!((named.name.as_str(), named.data), ("abc", [9_u8, 9].as_slice()));
    }

    #[test]
    fn refuses_a_section_that_runs_past_the_end_of_the_module() {
        assert!(module_sections(&module(&[&[1, 9, 0]])).is_err());
    }
}
