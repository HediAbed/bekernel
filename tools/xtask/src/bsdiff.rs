use crate::numeric::{signed, unsigned};
use crate::suffix_array::suffix_array;

const NEAR_GAIN: i64 = 8;
const FAR_DISTANCE: i64 = 4096;
const FAR_GAIN: i64 = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Control {
    pub add: usize,
    pub copy: usize,
    pub seek: i64,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Diff {
    pub controls: Vec<Control>,
    pub differences: Vec<u8>,
    pub extra: Vec<u8>,
}

#[derive(Default)]
struct State {
    scan: i64,
    length: i64,
    position: i64,
    last_scan: i64,
    last_position: i64,
    offset: i64,
}

fn at(bytes: &[u8], index: i64) -> Option<u8> {
    usize::try_from(index).ok().and_then(|index| bytes.get(index)).copied()
}

fn common_length(a: &[u8], a_start: usize, b: &[u8], b_start: usize) -> usize {
    a[a_start..].iter().zip(&b[b_start..]).take_while(|(left, right)| left == right).count()
}

fn suffix_precedes(a: &[u8], a_start: usize, b: &[u8], b_start: usize) -> bool {
    let limit = (a.len() - a_start).min(b.len() - b_start);
    let length = common_length(a, a_start, b, b_start);
    if length == limit {
        a.len() - a_start < b.len() - b_start
    } else {
        a[a_start + length] < b[b_start + length]
    }
}

fn longest_match(order: &[usize], a: &[u8], b: &[u8], b_start: usize) -> (i64, i64) {
    let (mut low, mut high) = (0_usize, a.len());
    while high - low > 1 {
        let middle = low + ((high - low) >> 1);
        if suffix_precedes(a, order[middle], b, b_start) {
            low = middle;
        } else {
            high = middle;
        }
    }
    let low_length = common_length(a, order[low], b, b_start);
    let high_length = common_length(a, order[high], b, b_start);
    if low_length > high_length {
        (signed(low_length), signed(order[low]))
    } else {
        (signed(high_length), signed(order[high]))
    }
}

fn scan_forward(a: &[u8], b: &[u8], order: &[usize], state: &mut State) -> i64 {
    let mut agreeing = 0_i64;
    state.scan += state.length;
    let mut counted = state.scan;
    while state.scan < signed(b.len()) {
        let (length, position) = longest_match(order, a, b, unsigned(state.scan));
        state.length = length;
        state.position = position;
        while counted < state.scan + state.length {
            if counted + state.offset < signed(a.len()) && at(a, counted + state.offset) == at(b, counted) {
                agreeing += 1;
            }
            counted += 1;
        }
        let near = (state.position - state.scan - state.offset).abs() <= FAR_DISTANCE;
        let gain = if near { NEAR_GAIN } else { FAR_GAIN };
        if (state.length == agreeing && state.length != 0) || state.length > agreeing + gain {
            break;
        }
        let shifted = state.scan + state.offset;
        if shifted < signed(a.len()) && at(a, shifted) == at(b, state.scan) {
            agreeing -= 1;
        }
        state.scan += 1;
    }
    agreeing
}

fn forward_extent(a: &[u8], b: &[u8], state: &State) -> i64 {
    let (mut matches, mut best_matches, mut extent) = (0_i64, 0_i64, 0_i64);
    let mut index = 0_i64;
    while state.last_scan + index < state.scan && state.last_position + index < signed(a.len()) {
        if at(a, state.last_position + index) == at(b, state.last_scan + index) {
            matches += 1;
        }
        index += 1;
        if matches + matches - index > best_matches + best_matches - extent {
            best_matches = matches;
            extent = index;
        }
    }
    extent
}

fn backward_extent(a: &[u8], b: &[u8], state: &State) -> i64 {
    let (mut matches, mut best_matches, mut extent) = (0_i64, 0_i64, 0_i64);
    let mut index = 1_i64;
    while state.scan >= state.last_scan + index && state.position >= index {
        if at(a, state.position - index) == at(b, state.scan - index) {
            matches += 1;
        }
        if matches + matches - index > best_matches + best_matches - extent {
            best_matches = matches;
            extent = index;
        }
        index += 1;
    }
    extent
}

fn resolve_overlap(a: &[u8], b: &[u8], state: &State, forward: i64, backward: i64) -> (i64, i64) {
    let overlap = state.last_scan + forward - (state.scan - backward);
    let (mut score, mut best_score, mut split) = (0_i64, 0_i64, 0_i64);
    for index in 0..overlap {
        if at(b, state.last_scan + forward - overlap + index)
            == at(a, state.last_position + forward - overlap + index)
        {
            score += 1;
        }
        if at(b, state.scan - backward + index) == at(a, state.position - backward + index) {
            score -= 1;
        }
        if score > best_score {
            best_score = score;
            split = index + 1;
        }
    }
    (forward + split - overlap, backward - split)
}

fn extents(a: &[u8], b: &[u8], state: &State) -> (i64, i64) {
    let forward = forward_extent(a, b, state);
    let backward = if state.scan < signed(b.len()) { backward_extent(a, b, state) } else { 0 };
    if state.last_scan + forward > state.scan - backward {
        resolve_overlap(a, b, state, forward, backward)
    } else {
        (forward, backward)
    }
}

pub fn diff(a: &[u8], b: &[u8]) -> Diff {
    let order = suffix_array(a);
    let mut result = Diff::default();
    let mut state = State::default();
    while state.scan < signed(b.len()) {
        let agreeing = scan_forward(a, b, &order, &mut state);
        if state.length == agreeing && state.scan != signed(b.len()) {
            continue;
        }
        let (forward, backward) = extents(a, b, &state);
        for index in 0..forward {
            let target = at(b, state.last_scan + index).unwrap_or_default();
            let source = at(a, state.last_position + index).unwrap_or_default();
            result.differences.push(target.wrapping_sub(source));
        }
        let copied = state.scan - backward - (state.last_scan + forward);
        for index in 0..copied {
            result.extra.push(at(b, state.last_scan + forward + index).unwrap_or_default());
        }
        result.controls.push(Control {
            add: unsigned(forward),
            copy: unsigned(copied),
            seek: state.position - backward - (state.last_position + forward),
        });
        state.last_scan = state.scan - backward;
        state.last_position = state.position - backward;
        state.offset = state.position - state.scan;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(a: &[u8], diff: &Diff, length: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(length);
        let (mut source, mut differences, mut extra) = (0_i64, 0_usize, 0_usize);
        for Control { add, copy, seek } in &diff.controls {
            for offset in 0..*add {
                let from = a[unsigned(source) + offset];
                out.push(from.wrapping_add(diff.differences[differences + offset]));
            }
            source += signed(*add);
            differences += add;
            out.extend_from_slice(&diff.extra[extra..extra + copy]);
            extra += copy;
            source += seek;
        }
        out
    }

    #[test]
    fn a_diff_applied_to_its_base_gives_the_target() {
        let base: Vec<u8> = (0..4000_u32).map(|index| u8::try_from(index * 31 % 251).unwrap()).collect();
        let mut target = base.clone();
        target[100] ^= 0xff;
        target.splice(2000..2000, [7_u8; 40]);
        target.truncate(3900);
        let result = diff(&base, &target);
        assert_eq!(apply(&base, &result, target.len()), target);
    }

    #[test]
    fn a_target_of_nothing_needs_no_controls() {
        assert_eq!(diff(b"abc", b""), Diff::default());
    }
}
