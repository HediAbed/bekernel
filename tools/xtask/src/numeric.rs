pub fn signed(value: usize) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

pub fn unsigned(value: i64) -> usize {
    usize::try_from(value).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_between_sizes_and_signed_offsets_without_wrapping() {
        assert_eq!(signed(7), 7);
        assert_eq!(unsigned(7), 7);
        assert_eq!(unsigned(-1), 0);
    }
}
