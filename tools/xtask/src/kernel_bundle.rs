use kernel_abi::{CMDLINE_SECTION, DATADISK_SECTION, GZIP_MAGIC, INITRD_SECTION};

use crate::XtaskError;
use kernel_image::{
    ByteWriter, CUSTOM_SECTION_ID, SMP_PATCH_SECTION, SectionSpan, WASM_HEADER_BYTES, custom_section,
    module_sections,
};

const SECTION_PREFIX: &str = "bekernel.";
const BANNER_START: &[u8] = b"Linux version ";
const BANNER_END_BYTES: [u8; 2] = [0x00, 0x0a];
const BUILD_MARK: &str = ") #";
const BUILD_MARK_PREFIX_LENGTH: usize = 2;
const SMP_WORD: &str = "SMP";
const SMP_WORD_INDEX: usize = 1;

pub struct BundleInputs<'a> {
    pub kernel: &'a [u8],
    pub initrd: &'a [u8],
    pub cmdline: &'a str,
    pub datadisk: &'a [u8],
    pub smp: &'a [u8],
}

pub struct Bundle {
    pub bytes: Vec<u8>,
    pub kernel_bytes: usize,
    pub patch_bytes: usize,
}

fn bundle_error(message: impl Into<String>) -> XtaskError {
    XtaskError::KernelFormat(format!("bundle: {}", message.into()))
}

pub fn custom_section_bytes(name: &str, payload: &[u8]) -> Vec<u8> {
    let mut name_length = ByteWriter::new();
    name_length.uleb(name.len() as u64);
    let size = name_length.len() + name.len() + payload.len();
    let mut section = ByteWriter::new();
    section.append(&[CUSTOM_SECTION_ID]);
    section.uleb(size as u64);
    section.append(name_length.written());
    section.append(name.as_bytes());
    section.append(payload);
    section.into_bytes()
}

fn is_own_section(wasm: &[u8], span: &SectionSpan) -> Result<bool, XtaskError> {
    if span.id != CUSTOM_SECTION_ID {
        return Ok(false);
    }
    Ok(custom_section(wasm, span)?.name.starts_with(SECTION_PREFIX))
}

fn banner(wasm: &[u8]) -> String {
    let mut found = String::new();
    let mut from = 0;
    while let Some(offset) = wasm
        .get(from..)
        .and_then(|rest| rest.windows(BANNER_START.len()).position(|window| window == BANNER_START))
    {
        let at = from + offset;
        from = at + 1;
        let next = wasm.get(at + BANNER_START.len()).copied();
        if !next.is_some_and(|byte| byte.is_ascii_digit()) {
            continue;
        }
        let end = wasm[at..]
            .iter()
            .position(|byte| BANNER_END_BYTES.contains(byte))
            .map_or(wasm.len(), |length| at + length);
        found = wasm[at..end].iter().map(|byte| char::from(*byte)).collect();
    }
    found
}

fn build_part(text: &str) -> Option<(&str, &str)> {
    let mark = text.rfind(BUILD_MARK)?;
    Some(text.split_at(mark + BUILD_MARK_PREFIX_LENGTH))
}

fn smp_pair_error(single: &[u8], smp: &[u8]) -> Option<String> {
    let (single_banner, smp_banner) = (banner(single), banner(smp));
    let (Some((one_head, one_tail)), Some((many_head, many_tail))) =
        (build_part(&single_banner), build_part(&smp_banner))
    else {
        return Some("the kernel does not contain linux_banner".to_owned());
    };
    let mut words: Vec<&str> = many_tail.split(' ').collect();
    let single_says_smp = one_tail.split(' ').nth(SMP_WORD_INDEX) == Some(SMP_WORD);
    if words.get(SMP_WORD_INDEX) != Some(&SMP_WORD) || single_says_smp {
        return Some(
            "the banner of the SMP kernel must contain SMP, and the banner of the single-CPU kernel must not"
                .to_owned(),
        );
    }
    words.remove(SMP_WORD_INDEX);
    if one_head != many_head || one_tail != words.join(" ") {
        return Some(format!(
            "the two kernels were not built from the same source tree:\n  {single_banner}\n  {smp_banner}"
        ));
    }
    None
}

pub fn assemble(
    inputs: &BundleInputs,
    make_patch: impl FnOnce(&[u8], &[u8]) -> Result<Vec<u8>, XtaskError>,
) -> Result<Bundle, XtaskError> {
    let mut bytes = inputs.kernel[..WASM_HEADER_BYTES.min(inputs.kernel.len())].to_vec();
    for span in module_sections(inputs.kernel)? {
        if !is_own_section(inputs.kernel, &span)? {
            bytes.extend_from_slice(&inputs.kernel[span.start..span.end]);
        }
    }
    let kernel_bytes = bytes.len();
    bytes.extend(custom_section_bytes(INITRD_SECTION, inputs.initrd));
    bytes.extend(custom_section_bytes(CMDLINE_SECTION, inputs.cmdline.as_bytes()));
    if !inputs.datadisk.starts_with(&GZIP_MAGIC) {
        return Err(bundle_error("the template of the user disk must be a gzipped kwsparse image"));
    }
    bytes.extend(custom_section_bytes(DATADISK_SECTION, inputs.datadisk));
    let base = &bytes[..kernel_bytes];
    if let Some(mismatch) = smp_pair_error(base, inputs.smp) {
        return Err(bundle_error(mismatch));
    }
    let patch = make_patch(base, inputs.smp)?;
    bytes.extend(custom_section_bytes(SMP_PATCH_SECTION, &patch));
    Ok(Bundle { bytes, kernel_bytes, patch_bytes: patch.len() })
}
