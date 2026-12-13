const UINT32_RANGE: f64 = 4_294_967_296.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Size {
    pub width: f64,
    pub height: f64,
    pub dpi: Option<f64>,
}

#[must_use]
#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn to_uint32(value: f64) -> u32 {
    if value.is_finite() { value.trunc().rem_euclid(UINT32_RANGE) as u32 } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_numbers_the_way_a_data_view_stores_them() {
        assert_eq!(to_uint32(1280.9), 1280);
        assert_eq!(to_uint32(-1.0), u32::MAX);
        assert_eq!(to_uint32(UINT32_RANGE + 5.0), 5);
        assert_eq!(to_uint32(f64::NAN), 0);
        assert_eq!(to_uint32(f64::INFINITY), 0);
    }

    #[test]
    fn never_finds_an_unusable_size_equal_to_itself() {
        let size = Size { width: f64::NAN, height: 1.0, dpi: None };
        assert_ne!(size, size);
        let known = Size { width: 1.0, height: 2.0, dpi: Some(96.0) };
        assert_eq!(known, known);
        assert_ne!(known, Size { dpi: None, ..known });
    }
}
