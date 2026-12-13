use device_kit::number::exact_u32;

mod edid;
mod frames;

pub use edid::{fit_gpu_size, make_edid};
pub use frames::{FrameMemory, FramePublisher, FrameServed};

pub const BYTES_PER_PIXEL: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayMode {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplaySize {
    pub width: u32,
    pub height: u32,
}

impl DisplaySize {
    #[must_use]
    pub fn rounded(width: f64, height: f64) -> Self {
        let side = |pixels: f64| exact_u32(pixels.round()).unwrap_or_default();
        Self { width: side(width), height: side(height) }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Scanout<'a> {
    pub mode: DisplayMode,
    pub stride: u64,
    pub pixels: &'a [u8],
}

pub trait DisplayModel {
    fn mode(&self) -> Option<DisplayMode>;
    fn changes(&self) -> u64;
    fn scanout(&self) -> Option<Scanout<'_>>;
    fn set_dpi(&mut self, dpi: Option<f64>);
    fn set_size(&mut self, size: DisplaySize);
    fn resize(&mut self, size: DisplaySize) -> bool;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_from_the_page_is_rounded_to_whole_pixels_and_an_unusable_one_is_zero() {
        assert_eq!(DisplaySize::rounded(1279.6, 800.4), DisplaySize { width: 1280, height: 800 });
        assert_eq!(DisplaySize::rounded(-3.0, f64::NAN), DisplaySize { width: 0, height: 0 });
    }
}
