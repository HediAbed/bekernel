use std::cell::{Cell, RefCell};
use std::rc::Rc;

use host_browser::js::{Js, OWN_MEMORY};
use host_browser::{Handle, abi};
use host_core::{DisplayMode, DisplaySize, FrameServed, IRQ_VIRTIO};
use host_machine::{with_kernel, with_machine};

use crate::harness::{Case, Verdict, ensure, ensure_eq, in_worker, sync};

const PAGES: u32 = 32;
const PAGE_BYTES: usize = 65536;
const WORD_BYTES: usize = 4;
const IRQ_AT: usize = PAGES as usize * PAGE_BYTES - WORD_BYTES;
const GPU_DEVICE: i32 = 0;
const CONTROL_QUEUE: i32 = 0;
const CURSOR_QUEUE: i32 = 1;
const QUEUE_NUM: u16 = 8;
const DESCRIPTORS: usize = 0x1000;
const AVAILABLE: usize = 0x2000;
const USED: usize = 0x3000;
const CURSOR_DESCRIPTORS: usize = 0x4000;
const CURSOR_AVAILABLE: usize = 0x5000;
const CURSOR_USED: usize = 0x6000;
const CONFIG_AT: usize = 0x7000;
const CONFIG_BYTES: i32 = 16;
const REQUEST_AT: usize = 0x1_0000;
const RESPONSE_AT: usize = 0x1_1000;
const RESPONSE_ROOM: usize = 1024;
const PIXELS_AT: usize = 0x2_0000;
const STATUS_READY: i32 = 0xf;
const STATUS_RESET: i32 = 0;
const DESCRIPTOR_BYTES: usize = 16;
const FLAG_NEXT: u16 = 1;
const FLAG_WRITE: u16 = 2;
const AVAILABLE_INDEX_AT: usize = 2;
const AVAILABLE_RING_AT: usize = 4;
const HEADER_BYTES: usize = 24;
const PIXEL_BYTES: usize = 4;
const DIRECT_FORMAT: u32 = 2;
const NODATA: u32 = 0x1100;
const DISPLAY_INFO: u32 = 0x1101;
const INVALID_RESOURCE: u32 = 0x1203;
const GET_DISPLAY_INFO: u32 = 0x0100;
const CREATE_2D: u32 = 0x0101;
const SET_SCANOUT: u32 = 0x0103;
const FLUSH: u32 = 0x0104;
const TRANSFER: u32 = 0x0105;
const ATTACH_BACKING: u32 = 0x0106;
const DISPLAY_WIDTH_AT: usize = HEADER_BYTES + 8;
const DISPLAY_HEIGHT_AT: usize = HEADER_BYTES + 12;
const CONFIG_SCANOUTS_AT: usize = 8;
const SCREEN: DisplaySize = DisplaySize { width: 1280, height: 800 };
const OTHER: DisplaySize = DisplaySize { width: 1024, height: 768 };
const SMALL: (u32, u32) = (4, 2);
const LARGE: (u32, u32) = (8, 4);
const PATTERN_PERIOD: usize = 251;
const IRQ_PENDING_VRING: i32 = 1;
const IRQ_PENDING_CONFIG: i32 = 2;
const FRAME_HEADER: usize = 64;
const FRAME_SLOTS: usize = 3;
const FRAME_SLOT_WORD: usize = 4;
const FRAME_SLOT_WORDS: usize = 4;
const FRAME_SLOT_MASK: i32 = 3;
const SECOND_RESOURCE: u32 = 2;
const UNKNOWN_RESOURCE: u32 = 9;
const SECOND_PATTERN_SEED: usize = 3;
const OUTSIDE_RING: usize = 1;

macro_rules! screen {
    (|$screen:ident| $body:expr) => {
        with_machine(|machine| {
            let $screen = machine.screen();
            $body
        })
    };
}

pub fn cases() -> Vec<Case> {
    vec![
        in_worker(sync(
            "tells the guest the size the page wants and one scanout and raises the virtio line",
            tells_the_guest_the_size,
        )),
        in_worker(sync(
            "tells the page the mode the guest shows and gives it a frame buffer for it",
            tells_the_page_the_mode,
        )),
        in_worker(sync(
            "publishes the pixels of the scanout for the page to read and counts the frames",
            publishes_pixels,
        )),
        in_worker(sync(
            "makes a larger frame buffer for a larger mode and keeps counting the frames",
            larger_mode_larger_buffer,
        )),
        in_worker(sync(
            "answers a command about a resource it does not have and keeps the mode",
            unknown_resource,
        )),
        in_worker(sync("clears the mode when the guest resets the device", reset_clears_the_mode)),
        in_worker(sync(
            "raises the interrupt for a resize once the guest has asked for the size and for nothing before",
            resize_raises_after_the_guest_asked,
        )),
        in_worker(sync(
            "keeps a size the page sets without a hotplug for the next time the guest asks",
            size_without_hotplug,
        )),
        in_worker(sync("stops the device whose ring indices sit on an odd address", odd_ring_address)),
    ]
}

struct Rig {
    memory: Handle,
    modes: Rc<RefCell<Vec<(u32, u32)>>>,
    buffers: Rc<RefCell<Vec<(Handle, usize)>>>,
    logs: Rc<RefCell<Vec<String>>>,
    sent: Cell<u16>,
}

fn rig() -> Result<Rig, String> {
    let memory = abi::new_memory(PAGES, false).map_err(abi::error_message_of)?;
    let modes = Rc::new(RefCell::new(Vec::new()));
    let buffers = Rc::new(RefCell::new(Vec::new()));
    let logs = Rc::new(RefCell::new(Vec::new()));
    let (changed, buffered, log) = (Rc::clone(&modes), Rc::clone(&buffers), Rc::clone(&logs));
    with_machine(|machine| {
        machine.attach_own(OWN_MEMORY);
        machine.attach_guest(memory);
        machine.connect(Rc::new(|_| ()));
        machine
            .connect_host(Rc::new(move |_, line| log.borrow_mut().push(line.to_owned())), Rc::new(|_, _| ()));
        machine.enable_display(
            SCREEN,
            None,
            Rc::new(move |width, height| changed.borrow_mut().push((width, height))),
        );
        machine
            .enable_frames(Rc::new(move |buffer, capacity| buffered.borrow_mut().push((buffer, capacity))));
    });
    with_kernel(|kernel| kernel.attach_irq_word(u32::try_from(IRQ_AT).unwrap_or_default()));
    Ok(Rig { memory, modes, buffers, logs, sent: Cell::new(0) })
}

fn bytes_of(kind: u32, fields: &[u32]) -> Vec<u8> {
    let mut bytes = vec![0; HEADER_BYTES];
    bytes[..4].copy_from_slice(&kind.to_le_bytes());
    bytes.extend(fields.iter().flat_map(|field| field.to_le_bytes()));
    bytes
}

fn attach_request(resource: u32, address: usize, length: usize) -> Vec<u8> {
    let mut bytes = bytes_of(ATTACH_BACKING, &[resource, 1]);
    bytes.extend_from_slice(&u64::try_from(address).unwrap_or_default().to_le_bytes());
    bytes.extend_from_slice(&u32::try_from(length).unwrap_or_default().to_le_bytes());
    bytes.extend_from_slice(&[0; WORD_BYTES]);
    bytes
}

fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn pattern(length: usize, seed: usize) -> Vec<u8> {
    (0..length).map(|index| u8::try_from((index + seed) % PATTERN_PERIOD).unwrap_or_default()).collect()
}

impl Rig {
    fn write(&self, at: usize, bytes: &[u8]) {
        abi::copy_from_memory(self.memory, at, OWN_MEMORY, bytes);
    }

    fn read(&self, at: usize, length: usize) -> Vec<u8> {
        let mut bytes = vec![0; length];
        abi::copy_to_memory(OWN_MEMORY, &mut bytes, self.memory, at);
        bytes
    }

    fn raised(&self) -> Vec<u32> {
        let bits = abi::load(self.memory, IRQ_AT / WORD_BYTES).cast_unsigned();
        (0..u32::BITS).filter(|line| bits & (1 << line) != 0).collect()
    }

    fn config_bytes(&self) -> Vec<u8> {
        screen!(|screen| {
            screen.config(GPU_DEVICE, 0, i64::try_from(CONFIG_AT).unwrap_or_default(), CONFIG_BYTES, 0);
        });
        self.read(CONFIG_AT, usize::try_from(CONFIG_BYTES).unwrap_or_default())
    }

    fn clear_raised(&self) {
        abi::store(self.memory, IRQ_AT / WORD_BYTES, 0);
    }

    fn geometry(queue: i32) -> (usize, usize, usize) {
        if queue == CONTROL_QUEUE {
            (DESCRIPTORS, AVAILABLE, USED)
        } else {
            (CURSOR_DESCRIPTORS, CURSOR_AVAILABLE, CURSOR_USED)
        }
    }

    fn set_queue(queue: i32, available: Option<usize>) -> i32 {
        let (descriptors, own_available, used) = Self::geometry(queue);
        let place = |at: usize| i64::try_from(at).unwrap_or_default();
        let available = available.unwrap_or(own_available);
        screen!(|screen| {
            screen.queue_set(
                GPU_DEVICE,
                queue,
                i32::from(QUEUE_NUM),
                place(descriptors),
                place(available),
                place(used),
            )
        })
    }

    fn negotiate() {
        screen!(|screen| {
            screen.init(GPU_DEVICE);
            let offered = screen.features(GPU_DEVICE);
            screen.set_features(GPU_DEVICE, offered);
            screen.status(GPU_DEVICE, STATUS_READY);
        });
        Self::set_queue(CONTROL_QUEUE, None);
        Self::set_queue(CURSOR_QUEUE, None);
    }

    fn describe(&self, table: usize, index: usize, entry: (usize, usize, u16, u16)) {
        let (address, length, flags, next) = entry;
        let mut bytes = u64::try_from(address).unwrap_or_default().to_le_bytes().to_vec();
        bytes.extend_from_slice(&u32::try_from(length).unwrap_or_default().to_le_bytes());
        bytes.extend_from_slice(&flags.to_le_bytes());
        bytes.extend_from_slice(&next.to_le_bytes());
        self.write(table + index * DESCRIPTOR_BYTES, &bytes);
    }

    fn command_at(&self, bytes: &[u8], address: usize) -> Vec<u8> {
        self.write(REQUEST_AT, bytes);
        self.describe(DESCRIPTORS, 0, (address, bytes.len(), FLAG_NEXT, 1));
        self.describe(DESCRIPTORS, 1, (RESPONSE_AT, RESPONSE_ROOM, FLAG_WRITE, 0));
        let slot = usize::from(self.sent.get() % QUEUE_NUM);
        self.write(AVAILABLE + AVAILABLE_RING_AT + slot * 2, &0_u16.to_le_bytes());
        self.sent.set(self.sent.get().wrapping_add(1));
        self.write(AVAILABLE + AVAILABLE_INDEX_AT, &self.sent.get().to_le_bytes());
        screen!(|screen| screen.notify(GPU_DEVICE, CONTROL_QUEUE));
        self.read(RESPONSE_AT, RESPONSE_ROOM)
    }

    fn command(&self, bytes: &[u8]) -> Vec<u8> {
        self.command_at(bytes, REQUEST_AT)
    }

    fn show(&self, resource: u32, size: (u32, u32), seed: usize) -> Result<(), String> {
        let (width, height) = size;
        let bytes = usize::try_from(width * height).unwrap_or_default() * PIXEL_BYTES;
        self.write(PIXELS_AT, &pattern(bytes, seed));
        let rect = [0, 0, width, height];
        let answers = [
            self.command(&bytes_of(CREATE_2D, &[resource, DIRECT_FORMAT, width, height])),
            self.command(&attach_request(resource, PIXELS_AT, bytes)),
            self.command(&bytes_of(SET_SCANOUT, &[rect[0], rect[1], rect[2], rect[3], 0, resource])),
            self.command(&bytes_of(TRANSFER, &[rect[0], rect[1], rect[2], rect[3], 0, 0, resource, 0])),
            self.command(&bytes_of(FLUSH, &[rect[0], rect[1], rect[2], rect[3], resource, 0])),
        ];
        let kinds: Vec<u32> = answers.iter().map(|answer| word(answer, 0)).collect();
        ensure_eq(&kinds, &vec![NODATA; answers.len()], "the answers to showing a scanout")
    }

    fn front_frame(buffer: Handle, capacity: usize) -> (i32, (u32, u32), Vec<u8>) {
        let front = usize::try_from(abi::load(buffer, 0) & FRAME_SLOT_MASK).unwrap_or_default();
        let word_at = |index: usize| abi::load(buffer, FRAME_SLOT_WORD + front * FRAME_SLOT_WORDS + index);
        let size = (word_at(0).cast_unsigned(), word_at(1).cast_unsigned());
        let mut pixels = vec![0; usize::try_from(size.0 * size.1).unwrap_or_default() * PIXEL_BYTES];
        abi::copy_to_memory(OWN_MEMORY, &mut pixels, buffer, FRAME_HEADER + front * capacity);
        (word_at(2), size, pixels)
    }
}

fn tells_the_guest_the_size() -> Verdict {
    let rig = rig()?;
    Rig::negotiate();
    let config = rig.config_bytes();
    ensure_eq(&word(&config, CONFIG_SCANOUTS_AT), &1, "the scanouts in the config space")?;
    let info = rig.command(&bytes_of(GET_DISPLAY_INFO, &[]));
    ensure_eq(&word(&info, 0), &DISPLAY_INFO, "the answer type")?;
    let size = (word(&info, DISPLAY_WIDTH_AT), word(&info, DISPLAY_HEIGHT_AT));
    ensure_eq(&size, &(SCREEN.width, SCREEN.height), "the size the page wants")?;
    ensure_eq(&rig.raised(), &vec![IRQ_VIRTIO], "the lines raised")?;
    ensure_eq(&screen!(|screen| screen.interrupt(GPU_DEVICE)), &IRQ_PENDING_VRING, "the pending interrupt")
}

fn tells_the_page_the_mode() -> Verdict {
    let rig = rig()?;
    Rig::negotiate();
    rig.show(1, SMALL, 0)?;
    ensure_eq(&*rig.modes.borrow(), &vec![SMALL], "the modes the page was told")?;
    ensure_eq(&rig.buffers.borrow().len(), &1, "the frame buffers the page was given")?;
    let (buffer, capacity) = rig.buffers.borrow()[0];
    ensure_eq(
        &capacity,
        &(usize::try_from(SMALL.0 * SMALL.1).unwrap_or_default() * PIXEL_BYTES),
        "the capacity",
    )?;
    ensure_eq(
        &abi::length_of(buffer),
        &u64::try_from(FRAME_HEADER + FRAME_SLOTS * capacity).unwrap_or_default(),
        "the size",
    )?;
    ensure(buffer.instance_of("SharedArrayBuffer"), || "the frame buffer is not shared".to_owned())?;
    let mode = screen!(|screen| screen.mode());
    ensure_eq(&mode, &Some(DisplayMode { width: SMALL.0, height: SMALL.1 }), "the mode of the machine")
}

fn publishes_pixels() -> Verdict {
    let rig = rig()?;
    Rig::negotiate();
    rig.show(1, SMALL, 0)?;
    ensure_eq(&screen!(|screen| screen.serve(true, 0.0)), &FrameServed::Served, "the frame served")?;
    let (buffer, capacity) = rig.buffers.borrow()[0];
    let (sequence, size, pixels) = Rig::front_frame(buffer, capacity);
    ensure_eq(&size, &SMALL, "the size of the frame")?;
    ensure_eq(&pixels, &pattern(pixels.len(), 0), "the pixels of the frame")?;
    ensure_eq(&sequence, &1, "the sequence of the frame")
}

fn larger_mode_larger_buffer() -> Verdict {
    let rig = rig()?;
    Rig::negotiate();
    rig.show(1, SMALL, 0)?;
    screen!(|screen| screen.serve(true, 0.0));
    rig.show(SECOND_RESOURCE, LARGE, SECOND_PATTERN_SEED)?;
    ensure_eq(&*rig.modes.borrow(), &vec![SMALL, LARGE], "the modes the page was told")?;
    ensure_eq(&rig.buffers.borrow().len(), &2, "the frame buffers the page was given")?;
    let (buffer, capacity) = rig.buffers.borrow()[1];
    ensure_eq(
        &capacity,
        &(usize::try_from(LARGE.0 * LARGE.1).unwrap_or_default() * PIXEL_BYTES),
        "the capacity",
    )?;
    ensure_eq(&screen!(|screen| screen.serve(true, 1.0)), &FrameServed::Served, "the frame served")?;
    ensure_eq(&Rig::front_frame(buffer, capacity).0, &2, "the sequence after the second buffer")
}

fn unknown_resource() -> Verdict {
    let rig = rig()?;
    Rig::negotiate();
    rig.show(1, SMALL, 0)?;
    let unknown = rig.command(&bytes_of(SET_SCANOUT, &[0, 0, SMALL.0, SMALL.1, 0, UNKNOWN_RESOURCE]));
    ensure_eq(&word(&unknown, 0), &INVALID_RESOURCE, "the answer")?;
    ensure_eq(&*rig.modes.borrow(), &vec![SMALL], "the modes the page was told")
}

fn reset_clears_the_mode() -> Verdict {
    let rig = rig()?;
    Rig::negotiate();
    rig.show(1, SMALL, 0)?;
    screen!(|screen| screen.status(GPU_DEVICE, STATUS_RESET));
    ensure_eq(&*rig.modes.borrow(), &vec![SMALL, (0, 0)], "the modes the page was told")?;
    ensure_eq(&screen!(|screen| screen.mode()), &None, "the mode of the machine")?;
    ensure_eq(&screen!(|screen| screen.serve(true, 0.0)), &FrameServed::NoScreen, "the frame served")
}

fn resize_raises_after_the_guest_asked() -> Verdict {
    let rig = rig()?;
    Rig::negotiate();
    screen!(|screen| screen.resize(OTHER, None, true));
    ensure_eq(&rig.raised(), &Vec::new(), "the lines raised before the guest asked")?;
    rig.command(&bytes_of(GET_DISPLAY_INFO, &[]));
    rig.clear_raised();
    screen!(|screen| screen.interrupt(GPU_DEVICE));
    screen!(|screen| screen.resize(SCREEN, None, true));
    ensure_eq(&rig.raised(), &vec![IRQ_VIRTIO], "the lines raised after the guest asked")?;
    ensure_eq(&screen!(|screen| screen.interrupt(GPU_DEVICE)), &IRQ_PENDING_CONFIG, "the pending interrupt")?;
    let config = rig.config_bytes();
    ensure_eq(&word(&config, 0), &1, "the display event")
}

fn size_without_hotplug() -> Verdict {
    let rig = rig()?;
    Rig::negotiate();
    screen!(|screen| screen.resize(OTHER, None, false));
    let info = rig.command(&bytes_of(GET_DISPLAY_INFO, &[]));
    let size = (word(&info, DISPLAY_WIDTH_AT), word(&info, DISPLAY_HEIGHT_AT));
    ensure_eq(&size, &(OTHER.width, OTHER.height), "the size the guest is told")?;
    ensure_eq(&rig.raised(), &vec![IRQ_VIRTIO], "the lines raised")
}

fn odd_ring_address() -> Verdict {
    let rig = rig()?;
    Rig::negotiate();
    let accepted = Rig::set_queue(CONTROL_QUEUE, Some(PIXELS_AT + OUTSIDE_RING));
    ensure(accepted > 0, || format!("the queue geometry was refused with {accepted}"))?;
    rig.command(&bytes_of(GET_DISPLAY_INFO, &[]));
    ensure_eq(&rig.logs.borrow().len(), &1, "the lines logged")?;
    ensure(rig.logs.borrow()[0].contains("ring outside memory"), || format!("{:?}", rig.logs.borrow()))
}
