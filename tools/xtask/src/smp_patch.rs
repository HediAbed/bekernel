use sha2::{Digest, Sha256};

use crate::XtaskError;
use crate::bsdiff::{Control, Diff, diff};
use crate::remap_tables::{encode_remap, remap_tables};
use kernel_image::ByteWriter;
use kernel_image::apply_remap;

const PATCH_MAGIC: &[u8] = b"KWP1";
const REMAPPED_FLAG: u64 = 1;
const MIN_ZERO_RUN: usize = 4;

fn literal_end(bytes: &[u8], from: usize) -> usize {
    let mut end = from;
    while end < bytes.len() {
        if bytes[end] != 0 {
            end += 1;
            continue;
        }
        let mut run = end;
        while run < bytes.len() && bytes[run] == 0 && run - end < MIN_ZERO_RUN {
            run += 1;
        }
        if run - end >= MIN_ZERO_RUN || run == bytes.len() {
            break;
        }
        end = run;
    }
    end
}

fn zero_runs(bytes: &[u8]) -> Vec<u8> {
    let mut writer = ByteWriter::new();
    let mut position = 0;
    while position < bytes.len() {
        let zeros_end = position + bytes[position..].iter().take_while(|byte| **byte == 0).count();
        let end = literal_end(bytes, zeros_end);
        writer.uleb((zeros_end - position) as u64);
        writer.uleb((end - zeros_end) as u64);
        writer.append(&bytes[zeros_end..end]);
        position = end;
    }
    writer.into_bytes()
}

fn write_header(writer: &mut ByteWriter, base: &[u8], target: &[u8]) {
    writer.append(PATCH_MAGIC);
    writer.uleb(REMAPPED_FLAG);
    writer.uleb(base.len() as u64);
    writer.uleb(target.len() as u64);
    writer.append(&Sha256::digest(base));
    writer.append(&Sha256::digest(target));
}

fn write_controls(writer: &mut ByteWriter, controls: &[Control]) {
    writer.uleb(controls.len() as u64);
    for Control { add, copy, seek } in controls {
        writer.uleb(*add as u64);
        writer.uleb(*copy as u64);
        writer.zigzag(*seek);
    }
}

pub fn diff_section(difference: &Diff) -> Vec<u8> {
    let mut writer = ByteWriter::new();
    write_controls(&mut writer, &difference.controls);
    writer.append(&zero_runs(&difference.differences));
    writer.append(&difference.extra);
    writer.into_bytes()
}

pub fn make_patch(base: &[u8], target: &[u8], log: &mut dyn FnMut(&str)) -> Result<Vec<u8>, XtaskError> {
    let mut writer = ByteWriter::new();
    write_header(&mut writer, base, target);
    let tables = remap_tables(base, target)?;
    log(&format!("remap {}", tables.stats));
    writer.append(&encode_remap(&tables.remap));
    writer.append(&diff_section(&diff(&apply_remap(base, &tables.remap)?, target)));
    Ok(writer.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_zero_runs_as_gap_and_literal_lengths() {
        assert_eq!(zero_runs(&[0, 0, 0, 0, 0, 7, 8, 0, 0, 0, 0, 9]), [5, 2, 7, 8, 4, 1, 9]);
        assert_eq!(zero_runs(&[1, 2, 0, 3]), [0, 4, 1, 2, 0, 3]);
        assert_eq!(zero_runs(&[0, 0]), [2, 0]);
        assert_eq!(zero_runs(&[]), Vec::<u8>::new());
    }
}
