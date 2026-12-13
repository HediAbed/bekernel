use std::sync::mpsc::Sender;

pub use host_core::{BYTES_PER_PIXEL, DisplayMode, DisplaySize};
use host_core::{DisplayModel, Scanout, xrgb_to_rgba};

use crate::virtio::VirtioBus;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug)]
pub enum DisplayRequest {
    Frame(Sender<Option<Frame>>),
    Mode(Sender<Option<DisplayMode>>),
    Resize(DisplaySize),
}

#[must_use]
pub fn frame_of(bus: &VirtioBus) -> Option<Frame> {
    let Scanout { mode, stride, pixels } = bus.display()?.scanout()?;
    let (width, height) = (usize::try_from(mode.width).ok()?, usize::try_from(mode.height).ok()?);
    let rgba = xrgb_to_rgba(pixels, width, height, usize::try_from(stride).ok()?)?;
    Some(Frame { width: mode.width, height: mode.height, rgba })
}

#[must_use]
pub fn mode_of(bus: &VirtioBus) -> Option<DisplayMode> {
    bus.display().and_then(DisplayModel::mode)
}

#[must_use]
pub fn distinct_colors(frame: &Frame) -> usize {
    let mut seen = std::collections::HashSet::new();
    seen.extend(frame.rgba.as_chunks::<BYTES_PER_PIXEL>().0.iter().map(|pixel| u32::from_le_bytes(*pixel)));
    seen.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinct_colors_counts_each_pixel_value_once() {
        let frame = Frame { width: 3, height: 1, rgba: vec![1, 2, 3, 255, 1, 2, 3, 255, 9, 9, 9, 255] };
        assert_eq!(distinct_colors(&frame), 2);
    }
}
