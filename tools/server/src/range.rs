pub const UNIT: &str = "bytes";
const UNIT_SEPARATOR: char = '=';
const BOUND_SEPARATOR: char = '-';
const RANGE_LIST_SEPARATOR: char = ',';

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ByteRange {
    pub start: u64,
    pub end: u64,
}

impl ByteRange {
    #[must_use]
    pub const fn byte_count(self) -> u64 {
        self.end - self.start + 1
    }
}

#[must_use]
pub fn content_range(selected: ByteRange, length: u64) -> String {
    format!("{UNIT} {}-{}/{length}", selected.start, selected.end)
}

#[must_use]
pub fn unsatisfied_content_range(length: u64) -> String {
    format!("{UNIT} */{length}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangeOutcome {
    Full,
    Partial(ByteRange),
    Unsatisfiable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Bound {
    Missing,
    Number(u64),
    Invalid,
}

#[must_use]
pub fn resolve(header: &str, length: u64) -> RangeOutcome {
    let Some((unit, spec)) = header.split_once(UNIT_SEPARATOR) else {
        return RangeOutcome::Full;
    };
    if !unit.trim().eq_ignore_ascii_case(UNIT) || spec.contains(RANGE_LIST_SEPARATOR) {
        return RangeOutcome::Full;
    }
    let Some((first, last)) = spec.trim().split_once(BOUND_SEPARATOR) else {
        return RangeOutcome::Full;
    };
    match (bound(first), bound(last)) {
        (Bound::Missing, Bound::Number(suffix)) => suffix_range(suffix, length),
        (Bound::Number(start), Bound::Missing) => span(start, None, length),
        (Bound::Number(start), Bound::Number(end)) if start <= end => span(start, Some(end), length),
        _ => RangeOutcome::Full,
    }
}

fn bound(text: &str) -> Bound {
    let text = text.trim();
    if text.is_empty() {
        return Bound::Missing;
    }
    if !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Bound::Invalid;
    }
    text.parse().map_or(Bound::Invalid, Bound::Number)
}

fn suffix_range(suffix: u64, length: u64) -> RangeOutcome {
    if suffix == 0 || length == 0 {
        return RangeOutcome::Unsatisfiable;
    }
    RangeOutcome::Partial(ByteRange { start: length.saturating_sub(suffix), end: length - 1 })
}

fn span(start: u64, end: Option<u64>, length: u64) -> RangeOutcome {
    if start >= length {
        return RangeOutcome::Unsatisfiable;
    }
    let last = length - 1;
    RangeOutcome::Partial(ByteRange { start, end: end.map_or(last, |end| end.min(last)) })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LENGTH: u64 = 1000;

    fn partial(start: u64, end: u64) -> RangeOutcome {
        RangeOutcome::Partial(ByteRange { start, end })
    }

    #[test]
    fn explicit_range() {
        assert_eq!(resolve("bytes=0-99", LENGTH), partial(0, 99));
        assert_eq!(resolve("bytes=500-500", LENGTH), partial(500, 500));
    }

    #[test]
    fn explicit_range_end_is_clamped_to_length() {
        assert_eq!(resolve("bytes=900-5000", LENGTH), partial(900, 999));
    }

    #[test]
    fn open_ended_range() {
        assert_eq!(resolve("bytes=100-", LENGTH), partial(100, 999));
        assert_eq!(resolve("bytes=999-", LENGTH), partial(999, 999));
    }

    #[test]
    fn suffix_range_counts_from_the_end() {
        assert_eq!(resolve("bytes=-100", LENGTH), partial(900, 999));
        assert_eq!(resolve("bytes=-1", LENGTH), partial(999, 999));
    }

    #[test]
    fn suffix_longer_than_file_selects_everything() {
        assert_eq!(resolve("bytes=-5000", LENGTH), partial(0, 999));
    }

    #[test]
    fn start_past_the_end_is_unsatisfiable() {
        assert_eq!(resolve("bytes=1000-", LENGTH), RangeOutcome::Unsatisfiable);
        assert_eq!(resolve("bytes=1000-1999", LENGTH), RangeOutcome::Unsatisfiable);
        assert_eq!(resolve("bytes=5000-", LENGTH), RangeOutcome::Unsatisfiable);
    }

    #[test]
    fn zero_length_suffix_and_empty_file_are_unsatisfiable() {
        assert_eq!(resolve("bytes=-0", LENGTH), RangeOutcome::Unsatisfiable);
        assert_eq!(resolve("bytes=0-", 0), RangeOutcome::Unsatisfiable);
        assert_eq!(resolve("bytes=-5", 0), RangeOutcome::Unsatisfiable);
    }

    #[test]
    fn unusable_headers_fall_back_to_the_full_body() {
        for header in [
            "",
            "bytes",
            "bytes=",
            "bytes=-",
            "bytes=5",
            "bytes=9-3",
            "bytes=a-b",
            "bytes=+1-5",
            "bytes=0-5,10-15",
            "items=0-5",
            "bytes=99999999999999999999999-",
        ] {
            assert_eq!(resolve(header, LENGTH), RangeOutcome::Full, "{header}");
        }
    }

    #[test]
    fn unit_and_whitespace_are_tolerated() {
        assert_eq!(resolve("Bytes=0-9", LENGTH), partial(0, 9));
        assert_eq!(resolve("bytes= 0 - 9 ", LENGTH), partial(0, 9));
    }

    #[test]
    fn content_range_headers_state_the_inclusive_span_and_total() {
        assert_eq!(content_range(ByteRange { start: 10, end: 19 }, LENGTH), "bytes 10-19/1000");
        assert_eq!(unsatisfied_content_range(LENGTH), "bytes */1000");
    }

    #[test]
    fn range_length_is_inclusive() {
        assert_eq!(ByteRange { start: 10, end: 19 }.byte_count(), 10);
        assert_eq!(ByteRange { start: 0, end: 0 }.byte_count(), 1);
    }
}
