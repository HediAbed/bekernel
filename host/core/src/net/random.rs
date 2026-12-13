const FRACTION_BITS: u32 = 53;
const FRACTION_SCALE: f64 = 9_007_199_254_740_992.0;
const LOW_WORD_SCALE: f64 = 4_294_967_296.0;

#[must_use]
pub fn unit_interval(random: u64) -> f64 {
    let fraction = random >> (u64::BITS - FRACTION_BITS);
    let high = u32::try_from(fraction >> u32::BITS).unwrap_or_default();
    let low = u32::try_from(fraction & u64::from(u32::MAX)).unwrap_or_default();
    (f64::from(high) * LOW_WORD_SCALE + f64::from(low)) / FRACTION_SCALE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_smallest_and_the_largest_word_stay_inside_the_half_open_unit_interval() {
        assert!(unit_interval(0).abs() < f64::EPSILON);
        let largest = unit_interval(u64::MAX);
        assert!(largest < 1.0 && largest > 0.999_999);
    }

    #[test]
    fn the_top_bit_alone_is_one_half() {
        assert!((unit_interval(1 << (u64::BITS - 1)) - 0.5).abs() < f64::EPSILON);
    }
}
