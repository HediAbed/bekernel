use crate::wire::{BYTES_PER_PIXEL, Rect};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mode {
    pub width: u32,
    pub height: u32,
    pub stride: u64,
}

impl Mode {
    #[must_use]
    pub fn backend(rect: Rect) -> Self {
        Self { width: rect.width, height: rect.height, stride: u64::from(rect.width) * BYTES_PER_PIXEL }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    ClearDisplay,
    ShowResource { resource: u32, mode: Mode, start: u64 },
    ShowBackend { mode: Mode },
    Flush(Rect),
    Forget(u32),
}
