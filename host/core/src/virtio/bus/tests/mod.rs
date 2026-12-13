use std::cell::RefCell;
use std::rc::Rc;

use device_kit::Host;
use device_virtio::fake::FakeMemory;

use super::VirtioBus;
use crate::display::{DisplayModel, DisplaySize};
use crate::virtio::GpuModel;

const MEMORY_BYTES: usize = 1 << 20;
const GPU_DEVICE: i32 = 0;
const GPU_ID: i32 = 16;
const CONTROL: i32 = 0;
const CURSOR: i32 = 1;
const CONTROL_SIZE: i32 = 256;
const CURSOR_SIZE: i32 = 16;
const QUEUE_NUM: i32 = 8;
const DESCRIPTORS: i64 = 0x1000;
const AVAILABLE: i64 = 0x2000;
const USED: i64 = 0x3000;
const CURSOR_DESCRIPTORS: i64 = 0x4000;
const CURSOR_AVAILABLE: i64 = 0x5000;
const CURSOR_USED: i64 = 0x6000;
const REQUEST_AT: u64 = 0x1_0000;
const RESPONSE_AT: u64 = 0x1_1000;
const RESPONSE_ROOM: u32 = 1024;
const PIXELS_AT: u64 = 0x2_0000;
const CONFIG_AT: i64 = 0x7000;
const DESCRIPTOR_BYTES: u64 = 16;
const DESCRIPTOR_FLAGS_AT: u64 = 12;
const DESCRIPTOR_NEXT_AT: u64 = 14;
const DESCRIPTOR_LENGTH_AT: u64 = 8;
const FLAG_NEXT: u16 = 1;
const FLAG_WRITE: u16 = 2;
const AVAILABLE_INDEX_AT: i64 = 2;
const AVAILABLE_RING_AT: i64 = 4;
const USED_INDEX_AT: i64 = 2;
const USED_RING_AT: i64 = 4;
const USED_ENTRY_BYTES: i64 = 8;
const STATUS_READY: i32 = 0xf;
const STATUS_RESET: i32 = 0;
const VERSION_1: i64 = 1 << 32;
const EDID_FEATURE: i64 = 1 << 1;
const REFUSED_FEATURES: i32 = -22;
const NODATA: u32 = 0x1100;
const DISPLAY_INFO: u32 = 0x1101;
const EDID_RESPONSE: u32 = 0x1104;
const INVALID_RESOURCE: u32 = 0x1203;
const HEADER_BYTES: usize = 24;
const DISPLAY_INFO_BYTES: u32 = 24 + 16 * 24;
const FENCE_FLAG: u32 = 1;
const FENCE_ID: u64 = 42;
const IRQ_PENDING_VRING: i32 = 1;
const IRQ_PENDING_CONFIG: i32 = 2;
const DIRECT_FORMAT: u32 = 2;
const RESOURCE: u32 = 1;
const UNKNOWN_RESOURCE: u32 = 9;
const WIDTH: u32 = 4;
const HEIGHT: u32 = 2;
const PIXEL_BYTES: u32 = 4;
const GET_DISPLAY_INFO: u32 = 0x0100;
const CREATE_2D: u32 = 0x0101;
const SET_SCANOUT: u32 = 0x0103;
const FLUSH: u32 = 0x0104;
const TRANSFER: u32 = 0x0105;
const ATTACH_BACKING: u32 = 0x0106;
const GET_EDID: u32 = 0x010a;
const EDID_BYTES: usize = 128;
const EDID_HEADER: [u8; 8] = [0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00];
const DISPLAY_WIDTH_AT: usize = HEADER_BYTES + 8;
const DISPLAY_HEIGHT_AT: usize = HEADER_BYTES + 12;
const EDID_LENGTH_AT: usize = HEADER_BYTES;
const EDID_DATA_AT: usize = HEADER_BYTES + 8;
const CONFIG_BYTES: i32 = 16;
const CONFIG_EVENTS_AT: usize = 0;
const CONFIG_SCANOUTS_AT: usize = 8;
const CONFIG_SCANOUTS_OFFSET: i32 = 8;
const HEADER_LENGTH: u32 = 24;
const DISPLAY_EVENT: u32 = 1;
const SCREEN: DisplaySize = DisplaySize { width: 1280, height: 800 };
const OTHER_SCREEN: DisplaySize = DisplaySize { width: 1024, height: 768 };
const PATTERN_PERIOD: usize = 251;
const PIXEL_AREA_BYTES: usize = 4096;
const BAD_ADDRESS: u64 = 1 << 40;

struct Rig {
    bus: VirtioBus<FakeMemory>,
    log: Rc<RefCell<Vec<String>>>,
    sent: u16,
}

fn rig() -> Rig {
    let log = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&log);
    let mut memory = FakeMemory::with_size(MEMORY_BYTES);
    let pixels = usize::try_from(PIXELS_AT).unwrap();
    for (index, byte) in memory.0.memory.iter_mut().enumerate().skip(pixels).take(PIXEL_AREA_BYTES) {
        *byte = u8::try_from(index % PATTERN_PERIOD).unwrap();
    }
    let mut bus = VirtioBus::new(memory, Box::new(move |text| sink.borrow_mut().push(text.to_owned())));
    bus.add(Box::new(GpuModel::new(SCREEN, None)));
    Rig { bus, log, sent: 0 }
}

fn ready() -> Rig {
    let mut rig = rig();
    assert_eq!(rig.bus.init(GPU_DEVICE), GPU_ID);
    assert_eq!(rig.bus.set_features(GPU_DEVICE, rig.bus.features(GPU_DEVICE)), 0);
    rig.bus.status(GPU_DEVICE, STATUS_READY);
    let control = rig.bus.queue_set(GPU_DEVICE, CONTROL, QUEUE_NUM, DESCRIPTORS, AVAILABLE, USED);
    let cursor =
        rig.bus.queue_set(GPU_DEVICE, CURSOR, QUEUE_NUM, CURSOR_DESCRIPTORS, CURSOR_AVAILABLE, CURSOR_USED);
    assert!(control > 0 && cursor > 0);
    rig
}

fn header(kind: u32, flags: u32, fence: u64) -> Vec<u8> {
    let mut bytes = vec![0; HEADER_BYTES];
    bytes[..4].copy_from_slice(&kind.to_le_bytes());
    bytes[4..8].copy_from_slice(&flags.to_le_bytes());
    bytes[8..16].copy_from_slice(&fence.to_le_bytes());
    bytes
}

fn request(kind: u32, fields: &[u32]) -> Vec<u8> {
    let mut bytes = header(kind, 0, 0);
    for field in fields {
        bytes.extend_from_slice(&field.to_le_bytes());
    }
    bytes
}

fn attach(resource: u32, address: u64, length: u32) -> Vec<u8> {
    let mut bytes = request(ATTACH_BACKING, &[resource, 1]);
    bytes.extend_from_slice(&address.to_le_bytes());
    bytes.extend_from_slice(&length.to_le_bytes());
    bytes.extend_from_slice(&[0; 4]);
    bytes
}

fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

impl Rig {
    fn describe(&mut self, table: u64, index: u64, address: u64, length: u32, flags: u16, next: u16) {
        let at = table + index * DESCRIPTOR_BYTES;
        let memory = &mut self.bus.memory;
        memory.put_u64(at, address);
        memory.put_u32(at + DESCRIPTOR_LENGTH_AT, length);
        memory.put_u16(at + DESCRIPTOR_FLAGS_AT, flags);
        memory.put_u16(at + DESCRIPTOR_NEXT_AT, next);
    }

    fn offer(&mut self, available: i64, head: u16, queue: i32) {
        let slot = i64::from(self.sent % u16::try_from(QUEUE_NUM).unwrap());
        let memory = &mut self.bus.memory;
        memory.put_u16(u64::try_from(available + AVAILABLE_RING_AT + slot * 2).unwrap(), head);
        self.sent = self.sent.wrapping_add(1);
        memory.put_u16(u64::try_from(available + AVAILABLE_INDEX_AT).unwrap(), self.sent);
        self.bus.notify(GPU_DEVICE, queue);
    }

    fn send_at(&mut self, bytes: &[u8], address: u64) -> Vec<u8> {
        self.bus.memory.write_guest(REQUEST_AT, bytes).unwrap();
        let length = u32::try_from(bytes.len()).unwrap();
        let table = u64::try_from(DESCRIPTORS).unwrap();
        self.describe(table, 0, address, length, FLAG_NEXT, 1);
        self.describe(table, 1, RESPONSE_AT, RESPONSE_ROOM, FLAG_WRITE, 0);
        self.offer(AVAILABLE, 0, CONTROL);
        let mut response = vec![0; usize::try_from(RESPONSE_ROOM).unwrap()];
        self.bus.memory.read_guest(RESPONSE_AT, &mut response).unwrap();
        response
    }

    fn send(&mut self, bytes: &[u8]) -> Vec<u8> {
        self.send_at(bytes, REQUEST_AT)
    }

    fn used_count(&mut self) -> u16 {
        self.bus.memory.u16_at(u64::try_from(USED + USED_INDEX_AT).unwrap())
    }

    fn used_length(&mut self, index: i64) -> u32 {
        let at = USED + USED_RING_AT + index * USED_ENTRY_BYTES + 4;
        self.bus.memory.u32_at(u64::try_from(at).unwrap())
    }

    fn config(&mut self, offset: i32, length: i32) -> Vec<u8> {
        self.bus.config(GPU_DEVICE, offset, CONFIG_AT, length, 0);
        let mut bytes = vec![0; usize::try_from(length).unwrap()];
        self.bus.memory.read_guest(u64::try_from(CONFIG_AT).unwrap(), &mut bytes).unwrap();
        bytes
    }

    fn show_pixels(&mut self) {
        let bytes = WIDTH * HEIGHT * PIXEL_BYTES;
        assert_eq!(
            word(&self.send(&request(CREATE_2D, &[RESOURCE, DIRECT_FORMAT, WIDTH, HEIGHT])), 0),
            NODATA
        );
        assert_eq!(word(&self.send(&attach(RESOURCE, PIXELS_AT, bytes)), 0), NODATA);
        let rect = [0, 0, WIDTH, HEIGHT];
        let scanout = [rect[0], rect[1], rect[2], rect[3], 0, RESOURCE];
        assert_eq!(word(&self.send(&request(SET_SCANOUT, &scanout)), 0), NODATA);
        let transfer = [rect[0], rect[1], rect[2], rect[3], 0, 0, RESOURCE, 0];
        assert_eq!(word(&self.send(&request(TRANSFER, &transfer)), 0), NODATA);
        let flush = [rect[0], rect[1], rect[2], rect[3], RESOURCE, 0];
        assert_eq!(word(&self.send(&request(FLUSH, &flush)), 0), NODATA);
    }

    fn display(&self) -> &dyn DisplayModel {
        self.bus.display().unwrap()
    }
}

#[test]
fn a_bus_with_the_gpu_offers_one_device_with_its_features_and_two_queues() {
    let mut rig = rig();
    assert_eq!(rig.bus.init(GPU_DEVICE), GPU_ID);
    assert_eq!(rig.bus.init(GPU_DEVICE + 1), 0);
    let offered = rig.bus.features(GPU_DEVICE);
    assert_eq!(offered & (VERSION_1 | EDID_FEATURE), VERSION_1 | EDID_FEATURE);
    assert_eq!(rig.bus.set_features(GPU_DEVICE, offered), 0);
    assert_eq!(rig.bus.set_features(GPU_DEVICE, offered | 1), REFUSED_FEATURES);
    assert_eq!(
        (rig.bus.queue_max(GPU_DEVICE, CONTROL), rig.bus.queue_max(GPU_DEVICE, CURSOR)),
        (CONTROL_SIZE, CURSOR_SIZE)
    );
    assert_eq!(rig.bus.queue_max(GPU_DEVICE, CURSOR + 1), 0);
}

#[test]
fn a_bus_without_a_device_answers_no_device() {
    let mut bus = VirtioBus::new(FakeMemory::with_size(MEMORY_BYTES), Box::new(|_| ()));
    assert_eq!(
        (bus.init(GPU_DEVICE), bus.features(GPU_DEVICE), bus.queue_max(GPU_DEVICE, CONTROL)),
        (0, 0, 0)
    );
    assert!(bus.display().is_none());
}

#[test]
fn the_config_space_tells_the_guest_one_scanout_and_no_event() {
    let mut rig = ready();
    let config = rig.config(0, CONFIG_BYTES);
    assert_eq!(word(&config, CONFIG_EVENTS_AT), 0);
    assert_eq!(word(&config, CONFIG_SCANOUTS_AT), 1);
    assert_eq!(
        rig.config(CONFIG_SCANOUTS_OFFSET + 2, 4)[..2],
        config[CONFIG_SCANOUTS_AT + 2..CONFIG_SCANOUTS_AT + 4]
    );
}

#[test]
fn a_scanout_the_guest_sets_and_flushes_shows_its_pixels_and_raises_the_interrupt() {
    let mut rig = ready();
    assert!(rig.display().mode().is_none());
    rig.show_pixels();
    let mode = rig.display().mode().unwrap();
    assert_eq!((mode.width, mode.height), (WIDTH, HEIGHT));
    let scanout = rig.display().scanout().unwrap();
    let from = usize::try_from(PIXELS_AT).unwrap();
    let guest: Vec<u8> =
        (from..from + 32).map(|index| u8::try_from(index % PATTERN_PERIOD).unwrap()).collect();
    assert_eq!(scanout.pixels, guest.as_slice());
    assert_eq!(scanout.stride, u64::from(WIDTH * PIXEL_BYTES));
    assert_eq!(rig.display().changes(), 1);
    assert_eq!(rig.used_count(), 5);
    assert_eq!(rig.bus.interrupt(GPU_DEVICE), IRQ_PENDING_VRING);
    assert_eq!(rig.bus.memory.0.raised, 5);
}

#[test]
fn a_command_about_a_resource_the_device_does_not_have_keeps_the_mode_the_guest_showed() {
    let mut rig = ready();
    rig.show_pixels();
    let unknown = rig.send(&request(SET_SCANOUT, &[0, 0, WIDTH, HEIGHT, 0, UNKNOWN_RESOURCE]));
    assert_eq!(word(&unknown, 0), INVALID_RESOURCE);
    let mode = rig.display().mode().unwrap();
    assert_eq!((mode.width, mode.height), (WIDTH, HEIGHT));
}

#[test]
fn a_scanout_narrower_than_its_resource_shows_the_rows_of_the_resource_at_its_stride() {
    const RESOURCE_WIDTH: u32 = 8;
    const RESOURCE_HEIGHT: u32 = 4;
    let mut rig = ready();
    let bytes = RESOURCE_WIDTH * RESOURCE_HEIGHT * PIXEL_BYTES;
    assert_eq!(
        word(&rig.send(&request(CREATE_2D, &[RESOURCE, DIRECT_FORMAT, RESOURCE_WIDTH, RESOURCE_HEIGHT])), 0),
        NODATA
    );
    assert_eq!(word(&rig.send(&attach(RESOURCE, PIXELS_AT, bytes)), 0), NODATA);
    assert_eq!(word(&rig.send(&request(SET_SCANOUT, &[0, 0, WIDTH, HEIGHT, 0, RESOURCE])), 0), NODATA);
    let transfer = [0, 0, RESOURCE_WIDTH, RESOURCE_HEIGHT, 0, 0, RESOURCE, 0];
    assert_eq!(word(&rig.send(&request(TRANSFER, &transfer)), 0), NODATA);
    let flush = [0, 0, WIDTH, HEIGHT, RESOURCE, 0];
    assert_eq!(word(&rig.send(&request(FLUSH, &flush)), 0), NODATA);
    let mode = rig.display().mode().unwrap();
    assert_eq!((mode.width, mode.height), (WIDTH, HEIGHT));
    let scanout = rig.display().scanout().unwrap();
    let stride = usize::try_from(RESOURCE_WIDTH * PIXEL_BYTES).unwrap();
    assert_eq!(scanout.stride, u64::try_from(stride).unwrap());
    let from = usize::try_from(PIXELS_AT).unwrap();
    let pattern = |offset: usize| u8::try_from((from + offset) % PATTERN_PERIOD).unwrap();
    let row = usize::try_from(WIDTH * PIXEL_BYTES).unwrap();
    assert_eq!(scanout.pixels[..row], (0..row).map(pattern).collect::<Vec<_>>()[..]);
    assert_eq!(
        scanout.pixels[stride..stride + row],
        (stride..stride + row).map(pattern).collect::<Vec<_>>()[..]
    );
}

#[test]
fn a_response_is_as_long_as_the_answer_and_a_failed_command_still_gets_one() {
    let mut rig = ready();
    let info = rig.send(&request(GET_DISPLAY_INFO, &[]));
    assert_eq!(word(&info, 0), DISPLAY_INFO);
    assert_eq!(
        (word(&info, DISPLAY_WIDTH_AT), word(&info, DISPLAY_HEIGHT_AT)),
        (SCREEN.width, SCREEN.height)
    );
    let unknown = rig.send(&request(SET_SCANOUT, &[0, 0, WIDTH, HEIGHT, 0, RESOURCE]));
    assert_eq!(word(&unknown, 0), INVALID_RESOURCE);
    assert_eq!(rig.used_count(), 2);
    assert_eq!(rig.used_length(0), DISPLAY_INFO_BYTES);
    assert_eq!(rig.used_length(1), u32::try_from(HEADER_BYTES).unwrap());
}

#[test]
fn the_edid_of_the_screen_goes_to_the_guest_through_the_size_the_host_supplies() {
    let mut rig = ready();
    let response = rig.send(&request(GET_EDID, &[0, 0]));
    assert_eq!(word(&response, 0), EDID_RESPONSE);
    assert_eq!(usize::try_from(word(&response, EDID_LENGTH_AT)).unwrap(), EDID_BYTES);
    assert_eq!(response[EDID_DATA_AT..EDID_DATA_AT + EDID_HEADER.len()], EDID_HEADER);
}

#[test]
fn a_fenced_command_is_answered_with_its_fence() {
    let mut rig = ready();
    let mut fenced = header(GET_DISPLAY_INFO, FENCE_FLAG, FENCE_ID);
    fenced.extend_from_slice(&[]);
    let response = rig.send(&fenced);
    assert_eq!(word(&response, 0), DISPLAY_INFO);
    assert_eq!(word(&response, 4) & FENCE_FLAG, FENCE_FLAG);
    assert_eq!(u64::from_le_bytes(response[8..16].try_into().unwrap()), FENCE_ID);
}

#[test]
fn the_cursor_queue_is_drained_without_an_answer() {
    let mut rig = ready();
    let table = u64::try_from(CURSOR_DESCRIPTORS).unwrap();
    rig.describe(table, 0, REQUEST_AT, HEADER_LENGTH, 0, 0);
    rig.offer(CURSOR_AVAILABLE, 0, CURSOR);
    let used = u64::try_from(CURSOR_USED + USED_INDEX_AT).unwrap();
    assert_eq!(rig.bus.memory.u16_at(used), 1);
    assert_eq!(rig.used_length_of(CURSOR_USED, 0), 0);
    assert_eq!(rig.used_count(), 0);
}

impl Rig {
    fn used_length_of(&mut self, used: i64, index: i64) -> u32 {
        let at = used + USED_RING_AT + index * USED_ENTRY_BYTES + 4;
        self.bus.memory.u32_at(u64::try_from(at).unwrap())
    }
}

#[test]
fn a_chain_that_leaves_guest_memory_stops_the_device_and_says_so() {
    let mut rig = ready();
    rig.send_at(&request(GET_DISPLAY_INFO, &[]), BAD_ADDRESS);
    assert_eq!(rig.log.borrow().len(), 1);
    assert!(rig.log.borrow()[0].starts_with("[virtio] device 16: "), "{:?}", rig.log.borrow());
    assert!(rig.log.borrow()[0].ends_with("; the device stops"));
    assert_eq!(rig.used_count(), 0);
    rig.send(&request(GET_DISPLAY_INFO, &[]));
    assert_eq!(rig.used_count(), 0);
}

#[test]
fn a_reset_clears_the_scanout_and_a_resize_tells_the_guest_once() {
    let mut rig = ready();
    rig.show_pixels();
    rig.bus.status(GPU_DEVICE, STATUS_RESET);
    assert!(rig.display().mode().is_none());
    assert_eq!(rig.display().changes(), 2);

    let mut rig = ready();
    rig.send(&request(GET_DISPLAY_INFO, &[]));
    let before = rig.bus.memory.0.raised;
    rig.bus.resize_display(OTHER_SCREEN);
    assert_eq!(rig.bus.memory.0.raised, before + 1);
    assert_eq!(rig.bus.interrupt(GPU_DEVICE), IRQ_PENDING_VRING | IRQ_PENDING_CONFIG);
    assert_eq!(word(&rig.config(0, CONFIG_BYTES), CONFIG_EVENTS_AT), DISPLAY_EVENT);
    rig.send(&request(GET_DISPLAY_INFO, &[]));
    let told = rig.bus.memory.0.raised;
    rig.bus.resize_display(OTHER_SCREEN);
    assert_eq!(rig.bus.memory.0.raised, told);
}

#[test]
fn a_size_set_without_a_resize_is_what_the_next_display_info_reports() {
    let mut rig = ready();
    rig.bus.set_display_dpi(Some(96.0));
    rig.bus.set_display_size(OTHER_SCREEN);
    let info = rig.send(&request(GET_DISPLAY_INFO, &[]));
    assert_eq!(
        (word(&info, DISPLAY_WIDTH_AT), word(&info, DISPLAY_HEIGHT_AT)),
        (OTHER_SCREEN.width, OTHER_SCREEN.height)
    );
    assert_eq!(rig.bus.memory.0.raised, 1);
}
