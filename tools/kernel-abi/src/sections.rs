use wasmparser::{Parser, Payload};

use crate::AbiError;

const MODULE_START: u64 = 0;
pub const INITRD_SECTION: &str = "bekernel.initrd";
pub const CMDLINE_SECTION: &str = "bekernel.cmdline";
pub const DATADISK_SECTION: &str = "bekernel.datadisk";
pub const GZIP_MAGIC: [u8; 2] = [0x1f, 0x8b];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CustomSection<'a> {
    pub name: &'a str,
    pub data: &'a [u8],
}

pub fn custom_sections(module: &[u8]) -> Result<Vec<CustomSection<'_>>, AbiError> {
    let mut sections = Vec::new();
    for payload in Parser::new(MODULE_START).parse_all(module) {
        if let Payload::CustomSection(reader) = payload? {
            sections.push(CustomSection { name: reader.name(), data: reader.data() });
        }
    }
    Ok(sections)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MODULE: &str = r#"
        (module
          (@custom "bekernel.initrd" "cpio")
          (func (export "_start"))
          (@custom "bekernel.cmdline" "console=hvc0"))
    "#;

    #[test]
    fn lists_custom_sections_in_order_with_their_payloads() {
        let module = wat::parse_str(MODULE).unwrap();
        let sections = custom_sections(&module).unwrap();
        let listed: Vec<(&str, &[u8])> =
            sections.iter().map(|section| (section.name, section.data)).collect();
        assert_eq!(
            listed,
            vec![("bekernel.initrd", b"cpio".as_slice()), ("bekernel.cmdline", b"console=hvc0".as_slice())]
        );
    }

    #[test]
    fn refuses_bytes_that_are_not_a_module() {
        assert!(custom_sections(b"not wasm").is_err());
    }
}
