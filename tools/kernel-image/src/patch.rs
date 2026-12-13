use sha2::{Digest, Sha256};

use crate::ImageError;
use crate::leb::ByteReader;
use crate::remap::{apply_remap, decode_remap};
use crate::sections::{CUSTOM_SECTION_ID, WASM_HEADER_BYTES, custom_section, module_sections};

pub const SMP_PATCH_SECTION: &str = "bekernel.kernel.smp.kwpatch";
const PATCH_MAGIC: &[u8] = b"KWP1";
const REMAP_FLAG: u64 = 1;
const SHA256_BYTES: usize = 32;
const BUNDLE_SECTION_PREFIX: &str = "bekernel.";
const TRUNCATED_PATCH: &str = "kernel patch: truncated";

struct PatchHeader {
    remap: bool,
    base_length: usize,
    target_length: usize,
    base_sha256: [u8; SHA256_BYTES],
    target_sha256: [u8; SHA256_BYTES],
}

struct Control {
    add: usize,
    copy: usize,
    seek: i64,
}

fn patch_error(message: impl Into<String>) -> ImageError {
    ImageError::Format(format!("kernel patch: {}", message.into()))
}

fn digest_of(reader: &mut ByteReader) -> Result<[u8; SHA256_BYTES], ImageError> {
    reader.take(SHA256_BYTES)?.try_into().map_err(|_| patch_error("truncated digest"))
}

fn read_header(reader: &mut ByteReader) -> Result<PatchHeader, ImageError> {
    if reader.take(PATCH_MAGIC.len())? != PATCH_MAGIC {
        return Err(patch_error("not a KWP1 patch"));
    }
    let flags = reader.uleb()?;
    Ok(PatchHeader {
        remap: flags & REMAP_FLAG != 0,
        base_length: reader.uleb_usize()?,
        target_length: reader.uleb_usize()?,
        base_sha256: digest_of(reader)?,
        target_sha256: digest_of(reader)?,
    })
}

fn read_controls(reader: &mut ByteReader) -> Result<Vec<Control>, ImageError> {
    let count = reader.uleb_usize()?;
    let mut controls = Vec::with_capacity(count);
    for _ in 0..count {
        controls.push(Control {
            add: reader.uleb_usize()?,
            copy: reader.uleb_usize()?,
            seek: reader.zigzag()?,
        });
    }
    Ok(controls)
}

fn read_differences(reader: &mut ByteReader, total: usize) -> Result<Vec<u8>, ImageError> {
    let mut differences = vec![0_u8; total];
    let mut at = 0;
    while at < total {
        at += reader.uleb_usize()?;
        let literals = reader.uleb_usize()?;
        if at + literals > total {
            return Err(patch_error("corrupt difference bytes"));
        }
        differences[at..at + literals].copy_from_slice(reader.take(literals)?);
        at += literals;
    }
    Ok(differences)
}

fn reconstruct(
    source: &[u8],
    controls: &[Control],
    differences: &[u8],
    extra: &[u8],
    length: usize,
) -> Result<Vec<u8>, ImageError> {
    let mut out = vec![0_u8; length];
    let (mut written, mut source_at, mut difference_at, mut extra_at) = (0_usize, 0_i64, 0_usize, 0_usize);
    for control in controls {
        let corrupt = || patch_error("corrupt control");
        let source_start = usize::try_from(source_at).map_err(|_| corrupt())?;
        if written + control.add + control.copy > length || source_start + control.add > source.len() {
            return Err(corrupt());
        }
        for offset in 0..control.add {
            out[written + offset] =
                source[source_start + offset].wrapping_add(differences[difference_at + offset]);
        }
        written += control.add;
        source_at += i64::try_from(control.add).map_err(|_| corrupt())?;
        difference_at += control.add;
        let copied = extra.get(extra_at..extra_at + control.copy).ok_or_else(corrupt)?;
        out[written..written + control.copy].copy_from_slice(copied);
        written += control.copy;
        extra_at += control.copy;
        source_at += control.seek;
    }
    if written != length {
        return Err(patch_error("short output"));
    }
    Ok(out)
}

pub fn apply_kernel_patch(base: &[u8], patch: &[u8]) -> Result<Vec<u8>, ImageError> {
    let mut reader = ByteReader::new(patch, TRUNCATED_PATCH, 0);
    let header = read_header(&mut reader)?;
    if base.len() != header.base_length {
        return Err(patch_error(format!(
            "the base is {} bytes, the patch wants {}",
            base.len(),
            header.base_length
        )));
    }
    if Sha256::digest(base).as_slice() != header.base_sha256 {
        return Err(patch_error("the base module is not the one the patch was made for"));
    }
    let remapped;
    let source = if header.remap {
        remapped = apply_remap(base, &decode_remap(&mut reader)?)?;
        remapped.as_slice()
    } else {
        base
    };
    let controls = read_controls(&mut reader)?;
    let total: usize = controls.iter().map(|control| control.add).sum();
    let differences = read_differences(&mut reader, total)?;
    let out = reconstruct(source, &controls, &differences, reader.rest(), header.target_length)?;
    if Sha256::digest(&out).as_slice() != header.target_sha256 {
        return Err(patch_error("the result does not match the patch's hash"));
    }
    Ok(out)
}

pub fn smp_kernel_from_bundle(bundle: &[u8]) -> Result<Option<Vec<u8>>, ImageError> {
    let mut patch: Option<&[u8]> = None;
    let mut kernel: Vec<u8> = bundle[..WASM_HEADER_BYTES.min(bundle.len())].to_vec();
    let mut bundled: Vec<&[u8]> = Vec::new();
    for span in module_sections(bundle)? {
        let section = &bundle[span.start..span.end];
        if span.id != CUSTOM_SECTION_ID {
            kernel.extend_from_slice(section);
            continue;
        }
        let named = custom_section(bundle, &span)?;
        if named.name == SMP_PATCH_SECTION {
            patch = Some(named.data);
        } else if named.name.starts_with(BUNDLE_SECTION_PREFIX) {
            bundled.push(section);
        } else {
            kernel.extend_from_slice(section);
        }
    }
    let Some(patch) = patch else {
        return Ok(None);
    };
    let mut smp = apply_kernel_patch(&kernel, patch)?;
    for section in bundled {
        smp.extend_from_slice(section);
    }
    Ok(Some(smp))
}

#[cfg(test)]
mod tests {
    use crate::leb::ByteWriter;

    use super::*;

    const HEADER: [u8; 8] = [0, b'a', b's', b'm', 1, 0, 0, 0];
    const SHARED_PREFIX: usize = 4;
    const TAIL: &[u8] = b"tail";

    fn custom(name: &str, data: &[u8]) -> Vec<u8> {
        let mut body = ByteWriter::new();
        body.uleb(name.len() as u64);
        body.append(name.as_bytes());
        body.append(data);
        let mut section = ByteWriter::new();
        section.uleb(u64::from(CUSTOM_SECTION_ID));
        section.uleb(body.len() as u64);
        section.append(body.written());
        section.into_bytes()
    }

    fn patch_to_target(base: &[u8], target: &[u8], base_digest: &[u8]) -> Vec<u8> {
        let mut patch = ByteWriter::new();
        patch.append(PATCH_MAGIC);
        patch.uleb(0);
        patch.uleb(base.len() as u64);
        patch.uleb(target.len() as u64);
        patch.append(base_digest);
        patch.append(&Sha256::digest(target));
        patch.uleb(1);
        patch.uleb(SHARED_PREFIX as u64);
        patch.uleb((target.len() - SHARED_PREFIX) as u64);
        patch.uleb(0);
        patch.uleb(SHARED_PREFIX as u64);
        patch.uleb(0);
        patch.append(&target[SHARED_PREFIX..]);
        patch.into_bytes()
    }

    fn base_and_target() -> (Vec<u8>, Vec<u8>) {
        let base = [HEADER.as_slice(), &custom("name", b"x")].concat();
        let mut target = base[..SHARED_PREFIX].to_vec();
        target.extend_from_slice(TAIL);
        (base, target)
    }

    #[test]
    fn a_patch_turns_its_base_into_its_target_and_checks_both_hashes() {
        let (base, target) = base_and_target();
        let patch = patch_to_target(&base, &target, &Sha256::digest(&base));
        assert_eq!(apply_kernel_patch(&base, &patch).unwrap(), target);
        let other_base = [base.as_slice(), b"!"].concat();
        let error = apply_kernel_patch(&other_base, &patch).unwrap_err().to_string();
        assert!(error.contains("the base is"), "{error}");
        let mut changed = base.clone();
        let last = changed.len() - 1;
        changed[last] ^= 1;
        let error = apply_kernel_patch(&changed, &patch).unwrap_err().to_string();
        assert!(error.contains("not the one the patch was made for"), "{error}");
    }

    #[test]
    fn a_patch_that_is_not_one_or_is_cut_short_is_refused_by_name() {
        let (base, target) = base_and_target();
        assert!(apply_kernel_patch(&base, b"nope").unwrap_err().to_string().contains("not a KWP1 patch"));
        let patch = patch_to_target(&base, &target, &Sha256::digest(&base));
        for length in 0..patch.len() - 1 {
            assert!(apply_kernel_patch(&base, &patch[..length]).is_err(), "{length}");
        }
    }

    #[test]
    fn the_smp_kernel_of_a_bundle_is_the_base_patched_with_the_bundled_sections_kept_at_the_end() {
        let (base, target) = base_and_target();
        let patch = patch_to_target(&base, &target, &Sha256::digest(&base));
        let initrd = custom("bekernel.initrd", b"cpio");
        let bundle = [base.as_slice(), &custom(SMP_PATCH_SECTION, &patch), &initrd].concat();
        let smp = smp_kernel_from_bundle(&bundle).unwrap().unwrap();
        assert_eq!(smp, [target.as_slice(), &initrd].concat());
    }

    #[test]
    fn a_bundle_without_a_patch_has_no_smp_kernel() {
        let (base, _) = base_and_target();
        assert_eq!(smp_kernel_from_bundle(&base).unwrap(), None);
    }
}
