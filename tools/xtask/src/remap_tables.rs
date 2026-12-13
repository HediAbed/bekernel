use std::collections::HashMap;

use crate::XtaskError;
use crate::module_index::{ModuleIndex, index_module};
use kernel_image::ByteWriter;
use kernel_image::{DataRange, Remap};
use kernel_image::{Immediate, ImmediateKind, walk_body};

const DATA_START: i64 = 65_536;
const DATA_LIMIT: i64 = 1_073_741_824;
const RANGE_END_OFFSET: usize = 1;
const RANGE_DELTA_OFFSET: usize = 2;

pub struct RemapTables {
    pub remap: Remap,
    pub stats: String,
}

struct Matching {
    mapped: Vec<u32>,
    is_match: Vec<bool>,
    matched: usize,
}

fn index_error() -> XtaskError {
    XtaskError::KernelFormat("kernel remap: an index does not fit in 32 bits".to_owned())
}

fn match_by_key(base_keys: &[Option<&str>], target_keys: &[Option<&str>]) -> Result<Matching, XtaskError> {
    let mut by_key: HashMap<&str, usize> = HashMap::new();
    for (index, key) in target_keys.iter().enumerate() {
        if let Some(key) = key {
            by_key.entry(key).or_insert(index);
        }
    }
    let mut mapped = Vec::with_capacity(base_keys.len());
    let mut is_match = vec![false; base_keys.len()];
    let mut next_unmatched: usize = 0;
    let mut matched = 0;
    for (index, key) in base_keys.iter().enumerate() {
        if let Some(&target) = key.and_then(|key| by_key.get(key)) {
            next_unmatched = target + 1;
            mapped.push(u32::try_from(target).map_err(|_| index_error())?);
            matched += 1;
            is_match[index] = true;
        } else {
            mapped.push(u32::try_from(next_unmatched).map_err(|_| index_error())?);
            next_unmatched += 1;
        }
    }
    Ok(Matching { mapped, is_match, matched })
}

fn name_keys(count: usize, names: &HashMap<usize, String>) -> Vec<Option<&str>> {
    (0..count).map(|index| names.get(&index).map(String::as_str)).collect()
}

fn immediates(index: &ModuleIndex, function_index: usize) -> Result<Vec<Immediate>, XtaskError> {
    let (start, end) = index.bodies[function_index - index.func_imports.len()];
    let mut found = Vec::new();
    walk_body(index.wasm, start, end, &mut |immediate| {
        found.push(*immediate);
        Ok(())
    })?;
    Ok(found)
}

#[derive(Default)]
struct Votes {
    order: Vec<i64>,
    counts: HashMap<i64, Vec<(i64, usize)>>,
}

impl Votes {
    fn vote(&mut self, key: i64, value: i64) {
        let counts = self.counts.entry(key).or_insert_with(|| {
            self.order.push(key);
            Vec::new()
        });
        match counts.iter_mut().find(|(seen, _)| *seen == value) {
            Some((_, count)) => *count += 1,
            None => counts.push((value, 1)),
        }
    }

    fn most_voted(&self, key: i64) -> Option<i64> {
        let mut best = None;
        let mut best_count = 0;
        for (value, count) in self.counts.get(&key)? {
            if *count > best_count {
                best = Some(*value);
                best_count = *count;
            }
        }
        best
    }
}

fn is_address_kind(kind: ImmediateKind) -> bool {
    matches!(kind, ImmediateKind::Const32 | ImmediateKind::Const64 | ImmediateKind::Offset)
}

fn count_votes(
    base: &ModuleIndex,
    target: &ModuleIndex,
    functions: &Matching,
    global_votes: &mut Votes,
    data_votes: &mut Votes,
) -> Result<(), XtaskError> {
    for index in base.func_imports.len()..base.function_count {
        let matched = usize::try_from(functions.mapped[index]).map_err(|_| index_error())?;
        if !functions.is_match[index]
            || matched < target.func_imports.len()
            || matched >= target.function_count
        {
            continue;
        }
        let (base_values, target_values) = (immediates(base, index)?, immediates(target, matched)?);
        let same_kinds = base_values.len() == target_values.len()
            && base_values.iter().zip(&target_values).all(|(first, second)| first.kind == second.kind);
        if !same_kinds {
            continue;
        }
        for (from, to) in base_values.iter().zip(&target_values) {
            if from.kind == ImmediateKind::Global {
                global_votes.vote(from.value, to.value);
            } else if is_address_kind(from.kind)
                && from.value >= DATA_START
                && from.value < DATA_LIMIT
                && to.value >= DATA_START
            {
                data_votes.vote(from.value, to.value.saturating_sub(from.value));
            }
        }
    }
    Ok(())
}

fn merge_ranges(points: &[(i64, i64)]) -> Vec<DataRange> {
    let mut ranges: Vec<DataRange> = Vec::new();
    for (address, delta) in points {
        match ranges.last_mut() {
            Some(last) if last[RANGE_DELTA_OFFSET] == *delta => last[RANGE_END_OFFSET] = address + 1,
            _ => ranges.push([*address, address + 1, *delta]),
        }
    }
    ranges.retain(|range| range[RANGE_DELTA_OFFSET] != 0);
    ranges
}

struct Learned {
    globals: HashMap<usize, i64>,
    data: Vec<DataRange>,
}

fn learn(base: &ModuleIndex, target: &ModuleIndex, functions: &Matching) -> Result<Learned, XtaskError> {
    let (mut global_votes, mut data_votes) = (Votes::default(), Votes::default());
    count_votes(base, target, functions, &mut global_votes, &mut data_votes)?;
    let mut globals = HashMap::new();
    for key in &global_votes.order {
        if let (Ok(global), Some(value)) = (usize::try_from(*key), global_votes.most_voted(*key)) {
            globals.insert(global, value);
        }
    }
    let mut points: Vec<(i64, i64)> = data_votes
        .order
        .iter()
        .filter_map(|address| data_votes.most_voted(*address).map(|delta| (*address, delta)))
        .collect();
    points.sort_by_key(|point| point.0);
    Ok(Learned { globals, data: merge_ranges(&points) })
}

fn statistics(
    base: &ModuleIndex,
    functions: &Matching,
    named: &Matching,
    types: &Matching,
    learned: &Learned,
) -> String {
    let learned_globals = learned
        .globals
        .keys()
        .filter(|global| !named.is_match.get(**global).copied().unwrap_or(false))
        .count();
    format!(
        "functions {}/{}, globals {} by name + {learned_globals} learned/{}, types {}/{}, data ranges {}",
        functions.matched,
        base.function_count,
        named.matched,
        base.global_count,
        types.matched,
        base.types.len(),
        learned.data.len()
    )
}

pub fn remap_tables(base_module: &[u8], target_module: &[u8]) -> Result<RemapTables, XtaskError> {
    let base = index_module(base_module)?;
    let target = index_module(target_module)?;
    let functions = match_by_key(
        &name_keys(base.function_count, &base.func_names),
        &name_keys(target.function_count, &target.func_names),
    )?;
    let types = match_by_key(&type_keys(&base), &type_keys(&target))?;
    let learned = learn(&base, &target, &functions)?;
    let named = match_by_key(
        &name_keys(base.global_count, &base.global_names),
        &name_keys(target.global_count, &target.global_names),
    )?;
    let mut globals = Vec::with_capacity(named.mapped.len());
    for (index, value) in named.mapped.iter().enumerate() {
        globals.push(match learned.globals.get(&index) {
            Some(learned_value) if !named.is_match[index] => {
                u32::try_from(*learned_value).map_err(|_| index_error())?
            }
            _ => *value,
        });
    }
    let stats = statistics(&base, &functions, &named, &types, &learned);
    Ok(RemapTables {
        remap: Remap { funcs: functions.mapped, globals, types: types.mapped, data: learned.data },
        stats,
    })
}

fn type_keys<'a>(index: &'a ModuleIndex) -> Vec<Option<&'a str>> {
    index.types.iter().map(|key| Some(key.as_str())).collect()
}

fn write_index_map(writer: &mut ByteWriter, map: &[u32]) {
    writer.uleb(map.len() as u64);
    let mut previous: i64 = -1;
    for value in map {
        writer.zigzag(i64::from(*value) - previous - 1);
        previous = i64::from(*value);
    }
}

fn write_data_ranges(writer: &mut ByteWriter, data: &[DataRange]) {
    writer.uleb(data.len() as u64);
    let mut at = 0;
    for [start, end, delta] in data {
        writer.uleb((start - at).unsigned_abs());
        writer.uleb((end - start).unsigned_abs());
        writer.zigzag(*delta);
        at = *end;
    }
}

pub fn encode_remap(remap: &Remap) -> Vec<u8> {
    let mut writer = ByteWriter::new();
    for map in [&remap.funcs, &remap.globals, &remap.types] {
        write_index_map(&mut writer, map);
    }
    write_data_ranges(&mut writer, &remap.data);
    writer.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernel_image::{ByteReader, decode_remap};

    #[test]
    fn numbers_the_unmatched_entries_after_the_last_matched_one() {
        let base = [Some("a"), Some("b"), Some("c"), None];
        let target = [Some("c"), Some("a")];
        let matching = match_by_key(&base, &target).unwrap();
        assert_eq!(matching.mapped, [1, 2, 0, 1]);
        assert_eq!(matching.is_match, [true, false, true, false]);
        assert_eq!(matching.matched, 2);
    }

    #[test]
    fn the_first_target_entry_with_a_name_wins() {
        let matching = match_by_key(&[Some("a")], &[Some("x"), Some("a"), Some("a")]).unwrap();
        assert_eq!(matching.mapped, [1]);
    }

    #[test]
    fn merges_neighbouring_points_with_one_shift_and_drops_the_unshifted_ones() {
        let points = [(10, 5), (11, 5), (20, 5), (30, 0), (31, 0), (40, -2)];
        assert_eq!(merge_ranges(&points), [[10, 21, 5], [40, 41, -2]]);
    }

    #[test]
    fn an_encoded_remap_decodes_to_the_same_tables() {
        let remap = Remap {
            funcs: vec![3, 1, 2, 7],
            globals: vec![0, 4],
            types: Vec::new(),
            data: vec![[100, 140, 8], [200, 201, -16]],
        };
        let bytes = encode_remap(&remap);
        assert_eq!(decode_remap(&mut ByteReader::new(&bytes, "truncated", 0)).unwrap(), remap);
    }
}
