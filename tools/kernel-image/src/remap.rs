use crate::ImageError;
use crate::body::{Immediate, ImmediateKind, walk_body};
use crate::leb::{ByteReader, ByteWriter};
use crate::sections::{CODE_SECTION_ID, module_sections};

const RANGE_VALUES: usize = 3;
const RANGE_START: usize = 0;
const RANGE_END: usize = 1;
const RANGE_SHIFT: usize = 2;
const MAX_U32: i64 = 4_294_967_295;
const TRUNCATED_CODE: &str = "kernel remap: truncated code section";

pub type DataRange = [i64; RANGE_VALUES];

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Remap {
    pub funcs: Vec<u32>,
    pub globals: Vec<u32>,
    pub types: Vec<u32>,
    pub data: Vec<DataRange>,
}

fn index_error() -> ImageError {
    ImageError::Format("kernel remap: an index map holds a number outside the index range".to_owned())
}

fn read_index_map(reader: &mut ByteReader) -> Result<Vec<u32>, ImageError> {
    let count = reader.uleb_usize()?;
    let mut map = Vec::with_capacity(count);
    let mut previous: i64 = -1;
    for _ in 0..count {
        previous += 1 + reader.zigzag()?;
        map.push(u32::try_from(previous).map_err(|_| index_error())?);
    }
    Ok(map)
}

pub fn decode_remap(reader: &mut ByteReader) -> Result<Remap, ImageError> {
    let funcs = read_index_map(reader)?;
    let globals = read_index_map(reader)?;
    let types = read_index_map(reader)?;
    let ranges = reader.uleb_usize()?;
    let mut data = Vec::with_capacity(ranges);
    let mut at: i64 = 0;
    for _ in 0..ranges {
        at += i64::try_from(reader.uleb()?).map_err(|_| index_error())?;
        let start = at;
        at += i64::try_from(reader.uleb()?).map_err(|_| index_error())?;
        data.push([start, at, reader.zigzag()?]);
    }
    Ok(Remap { funcs, globals, types, data })
}

#[must_use]
pub fn map_data(data: &[DataRange], value: i64) -> i64 {
    let candidate = data.partition_point(|range| range[RANGE_END] <= value);
    match data.get(candidate) {
        Some(range) if range[RANGE_START] <= value => value + range[RANGE_SHIFT],
        _ => value,
    }
}

fn map_index(table: &[u32], value: i64) -> Option<i64> {
    let index = usize::try_from(value).ok()?;
    Some(table.get(index).map_or(value, |mapped| i64::from(*mapped)))
}

fn remapped_immediate(remap: &Remap, immediate: &Immediate) -> Option<i64> {
    let has_data = !remap.data.is_empty();
    let value = immediate.value;
    match immediate.kind {
        ImmediateKind::Func => map_index(&remap.funcs, value),
        ImmediateKind::Global => map_index(&remap.globals, value),
        ImmediateKind::Type | ImmediateKind::BlockType => map_index(&remap.types, value),
        ImmediateKind::Offset => has_data.then(|| map_data(&remap.data, value)),
        ImmediateKind::Const32 | ImmediateKind::Const64 => {
            if !has_data || immediate.is_big_number || value <= 0 || value > MAX_U32 {
                return None;
            }
            Some(map_data(&remap.data, value))
        }
    }
}

fn is_signed(kind: ImmediateKind) -> bool {
    matches!(kind, ImmediateKind::Const32 | ImmediateKind::Const64 | ImmediateKind::BlockType)
}

fn remap_function(
    base: &[u8],
    start: usize,
    end: usize,
    remap: &Remap,
    out: &mut ByteWriter,
) -> Result<(), ImageError> {
    out.reset();
    let mut copied_up_to = start;
    walk_body(base, start, end, &mut |immediate| {
        let Some(replacement) = remapped_immediate(remap, immediate) else {
            return Ok(());
        };
        if replacement == immediate.value {
            return Ok(());
        }
        out.append(&base[copied_up_to..immediate.start]);
        if is_signed(immediate.kind) {
            out.sleb(replacement);
        } else {
            out.uleb(u64::try_from(replacement).map_err(|_| index_error())?);
        }
        copied_up_to = immediate.end;
        Ok(())
    })?;
    out.append(&base[copied_up_to..end]);
    Ok(())
}

pub fn apply_remap(base: &[u8], remap: &Remap) -> Result<Vec<u8>, ImageError> {
    let Some(code) = module_sections(base)?.into_iter().find(|section| section.id == CODE_SECTION_ID) else {
        return Ok(base.to_vec());
    };
    let mut reader = ByteReader::new(base, TRUNCATED_CODE, code.payload);
    let functions = reader.uleb()?;
    let mut body = ByteWriter::new();
    body.uleb(functions);
    let mut rewritten = ByteWriter::new();
    for _ in 0..functions {
        let size = reader.uleb_usize()?;
        let start = reader.position();
        remap_function(base, start, start + size, remap, &mut rewritten)?;
        body.uleb(rewritten.len() as u64);
        body.append(rewritten.written());
        reader.set_position(start + size);
    }
    let mut out = ByteWriter::new();
    out.append(&base[..code.start]);
    out.uleb(u64::from(CODE_SECTION_ID));
    out.uleb(body.len() as u64);
    out.append(body.written());
    out.append(&base[code.end..]);
    Ok(out.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_a_value_through_the_range_that_holds_it() {
        let data = [[10, 20, 100], [30, 40, -5]];
        assert_eq!(map_data(&data, 9), 9);
        assert_eq!(map_data(&data, 10), 110);
        assert_eq!(map_data(&data, 19), 119);
        assert_eq!(map_data(&data, 20), 20);
        assert_eq!(map_data(&data, 35), 30);
        assert_eq!(map_data(&data, 40), 40);
    }

    #[test]
    fn decodes_index_maps_as_deltas_and_data_ranges_as_start_length_shift() {
        let mut writer = ByteWriter::new();
        for map in [[0_u64, 1].as_slice(), &[1], &[]] {
            writer.uleb(map.len() as u64);
            for _ in map {
                writer.uleb(2);
            }
        }
        writer.uleb(1);
        writer.uleb(100);
        writer.uleb(8);
        writer.uleb(3);
        let bytes = writer.into_bytes();
        let remap = decode_remap(&mut ByteReader::new(&bytes, "truncated", 0)).unwrap();
        assert_eq!(remap.funcs, [1, 3]);
        assert_eq!(remap.globals, [1]);
        assert_eq!(remap.types, Vec::<u32>::new());
        assert_eq!(remap.data, [[100, 108, -2]]);
    }
}
