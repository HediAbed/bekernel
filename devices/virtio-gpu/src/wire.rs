use crate::error::GpuError;

pub const HEADER_BYTES: usize = 24;
pub const BYTES_PER_PIXEL: u64 = 4;
pub const BACKING_ENTRY_BYTES: u64 = 16;
pub const BACKING_HEADER_BYTES: usize = HEADER_BYTES + 8;
pub const MAX_SCANOUTS: usize = 16;
pub const SCANOUT_ENTRY_BYTES: usize = 24;
pub const EDID_CAPACITY: usize = 1024;
pub const EDID_FIELD_BYTES: usize = 8;
pub const CONFIG_BYTES: usize = 16;
pub const SCANOUT_COUNT: u32 = 1;
pub const EVENT_DISPLAY: u32 = 1;

const U32_BYTES: usize = 4;
const RECT_WIDTH_AT: usize = 2 * U32_BYTES;
const RECT_HEIGHT_AT: usize = 3 * U32_BYTES;
const U64_BYTES: usize = 8;
const FLAGS_AT: usize = 4;
const FENCE_ID_AT: usize = 8;
const CONTEXT_AT: usize = 16;
const RING_AT: usize = 20;
const FLAG_FENCE: u32 = 1;
const FLAG_INFO_RING_IDX: u32 = 2;
const FENCE_FLAGS: u32 = FLAG_FENCE | FLAG_INFO_RING_IDX;
const DISPLAY_WIDTH_AT: usize = HEADER_BYTES + 8;
const DISPLAY_HEIGHT_AT: usize = HEADER_BYTES + 12;
const DISPLAY_ENABLED_AT: usize = HEADER_BYTES + 16;
const EDID_LENGTH_AT: usize = HEADER_BYTES;
const EDID_DATA_AT: usize = HEADER_BYTES + EDID_FIELD_BYTES;
const CONFIG_EVENTS_AT: usize = 0;
const CONFIG_SCANOUTS_AT: usize = 8;
const CONFIG_CAPSETS_AT: usize = 12;

pub mod command_type {
    pub const GET_DISPLAY_INFO: u32 = 0x0100;
    pub const RESOURCE_CREATE_2D: u32 = 0x0101;
    pub const RESOURCE_UNREF: u32 = 0x0102;
    pub const SET_SCANOUT: u32 = 0x0103;
    pub const RESOURCE_FLUSH: u32 = 0x0104;
    pub const TRANSFER_TO_HOST_2D: u32 = 0x0105;
    pub const RESOURCE_ATTACH_BACKING: u32 = 0x0106;
    pub const RESOURCE_DETACH_BACKING: u32 = 0x0107;
    pub const GET_CAPSET_INFO: u32 = 0x0108;
    pub const GET_EDID: u32 = 0x010a;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum ResponseType {
    NoData = 0x1100,
    DisplayInfo = 0x1101,
    Edid = 0x1104,
    Unspecified = 0x1200,
    OutOfMemory = 0x1201,
    InvalidScanout = 0x1202,
    InvalidResource = 0x1203,
    InvalidParameter = 0x1205,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    #[must_use]
    pub fn fits(self, width: u32, height: u32) -> bool {
        u64::from(self.x) + u64::from(self.width) <= u64::from(width)
            && u64::from(self.y) + u64::from(self.height) <= u64::from(height)
    }

    #[must_use]
    pub fn fits_numbers(self, width: f64, height: f64) -> bool {
        let right = f64::from(self.x) + f64::from(self.width);
        let bottom = f64::from(self.y) + f64::from(self.height);
        !(right > width || bottom > height)
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Fields<'a> {
    bytes: &'a [u8],
}

impl<'a> Fields<'a> {
    pub fn require(bytes: &'a [u8], length: u64) -> Result<Self, GpuError> {
        let held = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        if held < length { Err(GpuError::InvalidParameter) } else { Ok(Self { bytes }) }
    }

    #[must_use]
    pub fn u32_at(&self, at: usize) -> u32 {
        self.bytes
            .get(at..at + U32_BYTES)
            .and_then(|field| field.try_into().ok())
            .map_or(0, u32::from_le_bytes)
    }

    #[must_use]
    pub fn u64_at(&self, at: usize) -> u64 {
        self.bytes
            .get(at..at + U64_BYTES)
            .and_then(|field| field.try_into().ok())
            .map_or(0, u64::from_le_bytes)
    }

    #[must_use]
    pub fn rect_at(&self, at: usize) -> Rect {
        Rect {
            x: self.u32_at(at),
            y: self.u32_at(at + U32_BYTES),
            width: self.u32_at(at + RECT_WIDTH_AT),
            height: self.u32_at(at + RECT_HEIGHT_AT),
        }
    }
}

fn put(bytes: &mut [u8], at: usize, field: &[u8]) {
    if let Some(target) = bytes.get_mut(at..at + field.len()) {
        target.copy_from_slice(field);
    }
}

pub fn put_u32(bytes: &mut [u8], at: usize, value: u32) {
    put(bytes, at, &value.to_le_bytes());
}

#[must_use]
pub fn response(kind: ResponseType, length: usize) -> Vec<u8> {
    let mut bytes = vec![0; length];
    put_u32(&mut bytes, 0, kind as u32);
    bytes
}

#[must_use]
pub fn nodata() -> Vec<u8> {
    response(ResponseType::NoData, HEADER_BYTES)
}

#[must_use]
pub fn display_info(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = response(ResponseType::DisplayInfo, HEADER_BYTES + MAX_SCANOUTS * SCANOUT_ENTRY_BYTES);
    put_u32(&mut bytes, DISPLAY_WIDTH_AT, width);
    put_u32(&mut bytes, DISPLAY_HEIGHT_AT, height);
    put_u32(&mut bytes, DISPLAY_ENABLED_AT, 1);
    bytes
}

#[must_use]
pub fn edid(block: &[u8]) -> Vec<u8> {
    let mut bytes = response(ResponseType::Edid, EDID_DATA_AT + EDID_CAPACITY);
    let kept = &block[..block.len().min(EDID_CAPACITY)];
    put_u32(&mut bytes, EDID_LENGTH_AT, u32::try_from(block.len()).unwrap_or(u32::MAX));
    put(&mut bytes, EDID_DATA_AT, kept);
    bytes
}

#[must_use]
pub fn config(events_read: u32, capset_count: u32) -> Vec<u8> {
    let mut bytes = vec![0; CONFIG_BYTES];
    put_u32(&mut bytes, CONFIG_EVENTS_AT, events_read);
    put_u32(&mut bytes, CONFIG_SCANOUTS_AT, SCANOUT_COUNT);
    put_u32(&mut bytes, CONFIG_CAPSETS_AT, capset_count);
    bytes
}

pub fn command_type_of(request: &[u8]) -> Result<u32, GpuError> {
    if request.len() < HEADER_BYTES {
        return Err(GpuError::InvalidParameter);
    }
    Ok(Fields { bytes: request }.u32_at(0))
}

#[must_use]
pub fn is_fenced(request: &[u8]) -> bool {
    request.len() >= HEADER_BYTES && Fields { bytes: request }.u32_at(FLAGS_AT) & FLAG_FENCE != 0
}

pub fn copy_fence(request: &[u8], response: &mut [u8]) {
    if !is_fenced(request) || response.len() < HEADER_BYTES {
        return;
    }
    let (asked, answered) = (Fields { bytes: request }, Fields { bytes: response });
    let flags = answered.u32_at(FLAGS_AT) | (asked.u32_at(FLAGS_AT) & FENCE_FLAGS);
    put_u32(response, FLAGS_AT, flags);
    let copied = [(FENCE_ID_AT, U64_BYTES), (CONTEXT_AT, U32_BYTES), (RING_AT, 1)];
    for (at, length) in copied {
        if let Some(source) = request.get(at..at + length) {
            put(response, at, source);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(kind: u32, flags: u32) -> Vec<u8> {
        let mut bytes = vec![0; HEADER_BYTES];
        put_u32(&mut bytes, 0, kind);
        put_u32(&mut bytes, FLAGS_AT, flags);
        bytes
    }

    #[test]
    fn rejects_a_request_shorter_than_its_header() {
        assert_eq!(command_type_of(&[0; HEADER_BYTES - 1]), Err(GpuError::InvalidParameter));
        assert_eq!(command_type_of(&header(command_type::GET_EDID, 0)), Ok(command_type::GET_EDID));
    }

    #[test]
    fn requires_the_length_a_command_names_without_overflowing() {
        let bytes = [0_u8; 32];
        assert!(Fields::require(&bytes, 32).is_ok());
        assert_eq!(Fields::require(&bytes, 33).unwrap_err(), GpuError::InvalidParameter);
        assert_eq!(Fields::require(&bytes, u64::MAX).unwrap_err(), GpuError::InvalidParameter);
    }

    #[test]
    fn reads_little_endian_fields_and_rectangles() {
        let mut bytes = vec![0; 32];
        for (index, value) in [5_u32, 6, 7, 8].into_iter().enumerate() {
            put_u32(&mut bytes, index * U32_BYTES, value);
        }
        let fields = Fields::require(&bytes, 16).unwrap();
        assert_eq!(fields.rect_at(0), Rect { x: 5, y: 6, width: 7, height: 8 });
        assert_eq!(fields.u64_at(0), 5 | (6 << 32));
        assert_eq!(fields.u32_at(1000), 0);
    }

    #[test]
    fn tells_a_rectangle_that_leaves_its_resource() {
        let rect = Rect { x: u32::MAX, y: 0, width: 1, height: 1 };
        assert!(!rect.fits(u32::MAX, 1));
        assert!(Rect { x: 1, y: 1, width: 2, height: 2 }.fits(3, 3));
        assert!(!Rect { x: 1, y: 1, width: 3, height: 2 }.fits(3, 3));
        assert!(Rect { x: 0, y: 0, width: 4, height: 4 }.fits_numbers(f64::NAN, f64::NAN));
    }

    #[test]
    fn answers_a_fenced_request_with_its_fence_fields() {
        let mut request = header(command_type::RESOURCE_FLUSH, FLAG_FENCE | FLAG_INFO_RING_IDX | 4);
        put(&mut request, FENCE_ID_AT, &0x0102_0304_0506_0708_u64.to_le_bytes());
        put_u32(&mut request, CONTEXT_AT, 9);
        put(&mut request, RING_AT, &[3]);
        let mut answer = nodata();
        copy_fence(&request, &mut answer);
        let fields = Fields::require(&answer, HEADER_BYTES as u64).unwrap();
        assert_eq!(fields.u32_at(FLAGS_AT), FENCE_FLAGS);
        assert_eq!(fields.u64_at(FENCE_ID_AT), 0x0102_0304_0506_0708);
        assert_eq!(fields.u32_at(CONTEXT_AT), 9);
        assert_eq!(answer[RING_AT], 3);
    }

    #[test]
    fn leaves_an_unfenced_answer_alone() {
        let mut answer = nodata();
        copy_fence(&header(command_type::RESOURCE_FLUSH, 0), &mut answer);
        assert_eq!(answer, nodata());
    }

    #[test]
    fn lays_out_the_display_info_and_edid_answers() {
        let info = display_info(1280, 800);
        assert_eq!(info.len(), HEADER_BYTES + MAX_SCANOUTS * SCANOUT_ENTRY_BYTES);
        let fields = Fields::require(&info, 0).unwrap();
        assert_eq!(fields.u32_at(DISPLAY_WIDTH_AT), 1280);
        assert_eq!(fields.u32_at(DISPLAY_HEIGHT_AT), 800);
        assert_eq!(fields.u32_at(DISPLAY_ENABLED_AT), 1);
        let block = edid(&[7; 128]);
        assert_eq!(block.len(), EDID_DATA_AT + EDID_CAPACITY);
        assert_eq!(Fields::require(&block, 0).unwrap().u32_at(EDID_LENGTH_AT), 128);
        assert_eq!(&block[EDID_DATA_AT..EDID_DATA_AT + 129], &[[7; 128].as_slice(), &[0]].concat()[..]);
    }
}
