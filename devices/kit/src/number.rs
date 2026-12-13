const MAX_EXACT: f64 = 9_007_199_254_740_991.0;

#[must_use]
pub fn exact_u64(value: f64) -> Option<u64> {
    let whole = value.fract() == 0.0 && (0.0..=MAX_EXACT).contains(&value);
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let truncated = value as u64;
    whole.then_some(truncated)
}

#[must_use]
pub fn exact_u32(value: f64) -> Option<u32> {
    exact_u64(value).and_then(|whole| u32::try_from(whole).ok())
}

#[must_use]
pub fn exact_u16(value: f64) -> Option<u16> {
    exact_u64(value).and_then(|whole| u16::try_from(whole).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_whole_numbers_in_range() {
        assert_eq!(exact_u64(0.0), Some(0));
        assert_eq!(exact_u64(-0.0), Some(0));
        assert_eq!(exact_u64(4096.0), Some(4096));
        assert_eq!(exact_u64(MAX_EXACT), Some(9_007_199_254_740_991));
    }

    #[test]
    fn refuses_fractions_negatives_and_non_numbers() {
        for value in [0.5, -1.0, -0.5, f64::NAN, f64::INFINITY, f64::NEG_INFINITY, MAX_EXACT + 2.0, 1e300] {
            assert_eq!(exact_u64(value), None, "{value}");
        }
    }

    #[test]
    fn narrows_to_thirty_two_bits_without_wrapping() {
        assert_eq!(exact_u32(4_294_967_295.0), Some(u32::MAX));
        assert_eq!(exact_u32(4_294_967_296.0), None);
        assert_eq!(exact_u32(-1.0), None);
    }

    #[test]
    fn narrows_to_sixteen_bits_without_wrapping() {
        assert_eq!(exact_u16(65_535.0), Some(u16::MAX));
        assert_eq!(exact_u16(65_536.0), None);
    }
}
