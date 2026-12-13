use crate::display::BYTES_PER_PIXEL;

const OPAQUE_ALPHA: u32 = 0xff00_0000;
const RED_MASK: u32 = 0xff;
const GREEN_MASK: u32 = 0xff00;
const RED_TO_BLUE: u32 = 16;

pub fn xrgb_to_rgba_in_place(pixels: &mut [u8]) {
    for pixel in pixels.as_chunks_mut::<BYTES_PER_PIXEL>().0 {
        let packed = u32::from_le_bytes(*pixel);
        let swapped = OPAQUE_ALPHA
            | ((packed & RED_MASK) << RED_TO_BLUE)
            | (packed & GREEN_MASK)
            | ((packed >> RED_TO_BLUE) & RED_MASK);
        *pixel = swapped.to_le_bytes();
    }
}

#[must_use]
pub fn xrgb_to_rgba(source: &[u8], width: usize, height: usize, stride: usize) -> Option<Vec<u8>> {
    let row_bytes = width.checked_mul(BYTES_PER_PIXEL)?;
    if width == 0 || height == 0 || stride < row_bytes {
        return None;
    }
    let last_row_end = height.checked_sub(1)?.checked_mul(stride)?.checked_add(row_bytes)?;
    if source.len() < last_row_end {
        return None;
    }
    let mut rgba = Vec::with_capacity(row_bytes.checked_mul(height)?);
    for row in 0..height {
        rgba.extend_from_slice(&source[row * stride..row * stride + row_bytes]);
    }
    xrgb_to_rgba_in_place(&mut rgba);
    Some(rgba)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xrgb_pixels_become_rgba_with_the_stride_skipped() {
        let source = [1, 2, 3, 0, 4, 5, 6, 0, 9, 9, 9, 9, 7, 8, 9, 0, 10, 11, 12, 0, 9, 9, 9, 9];
        let rgba = xrgb_to_rgba(&source, 2, 2, 12).unwrap();
        assert_eq!(rgba, [3, 2, 1, 255, 6, 5, 4, 255, 9, 8, 7, 255, 12, 11, 10, 255]);
    }

    #[test]
    fn the_alpha_byte_of_the_source_is_ignored() {
        let mut pixels = [1, 2, 3, 77];
        xrgb_to_rgba_in_place(&mut pixels);
        assert_eq!(pixels, [3, 2, 1, 255]);
    }

    #[test]
    fn a_source_shorter_than_its_rows_is_refused() {
        assert!(xrgb_to_rgba(&[0; 15], 2, 2, 8).is_none());
        assert!(xrgb_to_rgba(&[], 1, 0, 4).is_none());
    }

    #[test]
    fn an_empty_picture_or_a_stride_below_the_row_is_refused_whatever_the_height() {
        assert!(xrgb_to_rgba(&[], 0, usize::MAX, 0).is_none());
        assert!(xrgb_to_rgba(&[0; 64], 0, 4, 0).is_none());
        assert!(xrgb_to_rgba(&[0; 64], 4, 4, 4).is_none());
        assert!(xrgb_to_rgba(&[0; 64], 4, usize::try_from(u32::MAX).unwrap(), 0).is_none());
    }
}
