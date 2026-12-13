use std::sync::Arc;

use kernel_abi::{AbiError, CMDLINE_SECTION, DATADISK_SECTION, INITRD_SECTION, custom_sections};

#[derive(Debug, thiserror::Error)]
pub enum BundleError {
    #[error("the kernel file is not a WebAssembly module: {0}")]
    Module(#[from] AbiError),
    #[error("the kernel file does not contain the section {0}")]
    Missing(&'static str),
    #[error("the {0} section is not valid UTF-8")]
    NotText(&'static str),
}

#[derive(Debug, Default)]
pub struct BundledBoot {
    pub initrd: Option<Arc<[u8]>>,
    pub cmdline: Option<String>,
    pub data_disk: Option<Vec<u8>>,
}

#[derive(Debug)]
pub struct BootSections {
    pub initrd: Arc<[u8]>,
    pub cmdline: String,
}

pub fn bundled_boot(wasm: &[u8]) -> Result<BundledBoot, BundleError> {
    let mut boot = BundledBoot::default();
    for section in custom_sections(wasm)? {
        match section.name {
            INITRD_SECTION => boot.initrd = Some(Arc::from(section.data)),
            CMDLINE_SECTION => {
                let text =
                    std::str::from_utf8(section.data).map_err(|_| BundleError::NotText(CMDLINE_SECTION))?;
                boot.cmdline = Some(text.to_owned());
            }
            DATADISK_SECTION => boot.data_disk = Some(section.data.to_vec()),
            _ => {}
        }
    }
    Ok(boot)
}

impl BundledBoot {
    pub fn boot_sections(self) -> Result<BootSections, BundleError> {
        Ok(BootSections {
            initrd: self.initrd.ok_or(BundleError::Missing(INITRD_SECTION))?,
            cmdline: self.cmdline.ok_or(BundleError::Missing(CMDLINE_SECTION))?,
        })
    }

    pub fn data_disk_template(self) -> Result<Vec<u8>, BundleError> {
        self.data_disk.ok_or(BundleError::Missing(DATADISK_SECTION))
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Write;

    use super::*;

    const LARGE_SECTION_BYTES: usize = 300;

    fn module(sections: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut text = String::from("(module\n");
        for (name, data) in sections {
            let _ = write!(text, "(@custom \"{name}\" \"");
            for byte in data {
                let _ = write!(text, "\\{byte:02x}");
            }
            text.push_str("\")\n");
        }
        text.push(')');
        wat::parse_str(text).unwrap()
    }

    #[test]
    fn reads_the_three_boot_sections_and_ignores_the_others() {
        let wasm = module(&[
            ("name", b"x".to_vec()),
            (INITRD_SECTION, b"cpio".to_vec()),
            (CMDLINE_SECTION, b"console=hvc0".to_vec()),
            (DATADISK_SECTION, b"disk".to_vec()),
        ]);
        let boot = bundled_boot(&wasm).unwrap();
        assert_eq!(boot.initrd.as_deref(), Some(b"cpio".as_slice()));
        assert_eq!(boot.cmdline.as_deref(), Some("console=hvc0"));
        assert_eq!(boot.data_disk.as_deref(), Some(b"disk".as_slice()));
    }

    #[test]
    fn a_section_larger_than_one_leb_byte_is_read_whole() {
        let large = vec![7_u8; LARGE_SECTION_BYTES];
        let boot = bundled_boot(&module(&[(INITRD_SECTION, large.clone())])).unwrap();
        assert_eq!(boot.initrd.as_deref(), Some(large.as_slice()));
    }

    #[test]
    fn a_bundle_without_boot_sections_is_refused_by_name() {
        let error = bundled_boot(&module(&[])).unwrap().boot_sections().unwrap_err();
        assert!(matches!(error, BundleError::Missing(INITRD_SECTION)), "{error}");
    }

    #[test]
    fn bytes_that_are_not_a_module_and_a_command_line_that_is_not_text_are_refused() {
        assert!(matches!(bundled_boot(b"not wasm at all"), Err(BundleError::Module(_))));
        let wasm = module(&[(CMDLINE_SECTION, vec![0xff, 0xfe])]);
        assert!(matches!(bundled_boot(&wasm), Err(BundleError::NotText(_))));
    }
}
