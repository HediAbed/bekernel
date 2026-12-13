use std::cell::RefCell;
use std::rc::Rc;

use host_browser::js::OWN_MEMORY;
use host_browser::{Handle, SharedRing, abi, request};
use host_core::{CLIPBOARD_PORT, FrameServed, IRQ_INPUT, IRQ_VSOCK, InputCommand};
use host_machine::{with_kernel, with_machine};

use crate::harness::{Case, Run, Verdict, asynchronous, ensure, ensure_eq, in_worker, sync};

const PAGES: u32 = 4;
const PAGE_BYTES: usize = 65536;
const IRQ_AT: usize = PAGES as usize * PAGE_BYTES - WORD_BYTES;
const WORD_BYTES: usize = 4;
const HEADER_AT: usize = 0x1000;
const PAYLOAD_AT: usize = 0x2000;
const RECEIVE_AT: usize = 0x4000;
const RECEIVE_ROOM: u32 = 65536;
const HEADER_BYTES: usize = 44;
const LENGTH_BYTES: usize = 4;
const GUEST_CID: u64 = 3;
const HOST_CID: u64 = 2;
const STREAM_TYPE: u16 = 1;
const GUEST_ALLOCATION: u32 = 65536;
const HELPER_PORT: u32 = 1022;
const OTHER_PORT: u32 = 1023;
const MIB: usize = 1_048_576;
const APPLY_WAIT_MS: f64 = 2000.0;
const GRACE_MS: f64 = 300.0;
const SRC_PORT_AT: usize = 16;
const DST_PORT_AT: usize = 20;
const LENGTH_AT: usize = 24;
const TYPE_AT: usize = 28;
const OP_AT: usize = 30;
const FLAGS_AT: usize = 32;
const ALLOCATION_AT: usize = 36;
const SRC_CID_AT: usize = 0;
const DST_CID_AT: usize = 8;
const OP_REQUEST: u16 = 1;
const OP_RESPONSE: u16 = 2;
const OP_RESET: u16 = 3;
const OP_SHUTDOWN: u16 = 4;
const OP_DATA: u16 = 5;
const KEYBOARD_OPEN: u32 = 1;
const TABLET_OPEN: u32 = 4;
const EVENT_AT: u64 = 128;
const EVENT_BYTES: usize = 12;
const KEY_A: u32 = 30;
const EV_KEY: u16 = 1;
const EV_SYN: u16 = 0;
const KEYBOARD_DEVICE: u16 = 0;
const NO_NETWORK: i64 = -1;
const FRAME_BYTES: i64 = 60;
const GPU_DEVICE: i32 = 0;
const NO_FEATURES: i64 = 0;

pub fn cases() -> Vec<Case> {
    vec![
        in_worker(asynchronous(
            "answers a guest connection to the clipboard port and raises the interrupt",
            answers_a_connection,
        )),
        in_worker(asynchronous("resets a connection to a port nobody listens on", resets_an_unlistened_port)),
        in_worker(asynchronous(
            "writes a text to the helper and tells the page once the helper confirmed it",
            writes_and_confirms,
        )),
        in_worker(asynchronous(
            "holds a text sent before any helper connected and writes only the latest to the first helper",
            holds_early_text,
        )),
        in_worker(asynchronous("hands the text the helper sends to the page", hands_text_to_the_page)),
        in_worker(asynchronous("puts a text together from the pieces the guest sends", puts_pieces_together)),
        in_worker(asynchronous("refuses a text above the limit and passes one at the limit", text_limit)),
        in_worker(asynchronous(
            "gives the link to a helper that greets and closes the connection of the old one",
            second_helper_takes_over,
        )),
        in_worker(asynchronous(
            "takes a new helper when the owner died without closing and sends it the text",
            dead_owner_is_replaced,
        )),
        in_worker(asynchronous(
            "closes a connection whose first frame is a text and keeps the link free",
            text_before_greeting,
        )),
        in_worker(asynchronous(
            "resets a helper that announces a frame above the limit and logs it",
            oversized_frame,
        )),
        in_worker(asynchronous(
            "lets a send that nobody confirmed go on after the wait",
            unconfirmed_send_goes_on,
        )),
        in_worker(asynchronous(
            "lets a send that waits on a helper go when the helper hangs up",
            hang_up_releases_the_send,
        )),
        in_worker(asynchronous("takes a new helper once the first one hung up", new_helper_after_hang_up)),
        in_worker(sync("tells the page which devices the guest opened", reports_open_devices)),
        in_worker(sync(
            "raises the input interrupt and hands the guest a key and its sync report",
            key_reaches_the_guest,
        )),
        in_worker(sync("without a network the guest finds no device and its frames go nowhere", no_network)),
        in_worker(sync("has no screen when the page gave no display", no_screen)),
        in_worker(sync(
            "offers the output rate of the ring when it has one and no card when it has none, and plays what the guest writes",
            sound_through_the_machine,
        )),
        in_worker(sync(
            "sets up and tears down a whole machine and leaves the handle table at its size",
            machine_cycle,
        )),
    ]
}

struct Rig {
    memory: Handle,
    logs: Rc<RefCell<Vec<String>>>,
    texts: Rc<RefCell<Vec<String>>>,
    sent: Rc<RefCell<Vec<(u32, String)>>>,
    states: Rc<RefCell<Vec<u32>>>,
}

fn rig() -> Result<Rig, String> {
    let memory = abi::new_memory(PAGES, false).map_err(abi::error_message_of)?;
    let logs = Rc::new(RefCell::new(Vec::new()));
    let texts = Rc::new(RefCell::new(Vec::new()));
    let sent = Rc::new(RefCell::new(Vec::new()));
    let states = Rc::new(RefCell::new(Vec::new()));
    let (log, text, answer, state) =
        (Rc::clone(&logs), Rc::clone(&texts), Rc::clone(&sent), Rc::clone(&states));
    with_machine(|machine| {
        machine.attach_own(OWN_MEMORY);
        machine.attach_guest(memory);
        machine
            .connect_host(Rc::new(move |_, line| log.borrow_mut().push(line.to_owned())), Rc::new(|_, _| ()));
        machine.connect(Rc::new(move |mask| state.borrow_mut().push(mask)));
        machine.enable_clipboard(
            Rc::new(move |_, copied| text.borrow_mut().push(copied.to_owned())),
            Rc::new(move |id, error| answer.borrow_mut().push((id, error.to_owned()))),
        );
    });
    with_kernel(|kernel| kernel.attach_irq_word(u32::try_from(IRQ_AT).unwrap_or_default()));
    Ok(Rig { memory, logs, texts, sent, states })
}

impl Rig {
    fn raised(&self) -> Vec<u32> {
        let bits = abi::load(self.memory, IRQ_AT / WORD_BYTES).cast_unsigned();
        (0..u32::BITS).filter(|line| bits & (1 << line) != 0).collect()
    }

    fn write(&self, at: usize, bytes: &[u8]) {
        abi::copy_from_memory(self.memory, at, OWN_MEMORY, bytes);
    }

    fn read(&self, at: usize, length: usize) -> Vec<u8> {
        let mut bytes = vec![0; length];
        abi::copy_to_memory(OWN_MEMORY, &mut bytes, self.memory, at);
        bytes
    }

    fn sent(&self) -> Vec<(u32, String)> {
        self.sent.borrow().clone()
    }

    fn texts(&self) -> Vec<String> {
        self.texts.borrow().clone()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Packet {
    src_port: u32,
    dst_port: u32,
    op: u16,
    payload: Vec<u8>,
}

fn word_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn half_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn guest_packet(src_port: u32, dst_port: u32, op: u16, payload: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0_u8; HEADER_BYTES];
    bytes[SRC_CID_AT..SRC_CID_AT + 8].copy_from_slice(&GUEST_CID.to_le_bytes());
    bytes[DST_CID_AT..DST_CID_AT + 8].copy_from_slice(&HOST_CID.to_le_bytes());
    bytes[SRC_PORT_AT..SRC_PORT_AT + 4].copy_from_slice(&src_port.to_le_bytes());
    bytes[DST_PORT_AT..DST_PORT_AT + 4].copy_from_slice(&dst_port.to_le_bytes());
    bytes[LENGTH_AT..LENGTH_AT + 4]
        .copy_from_slice(&u32::try_from(payload.len()).unwrap_or_default().to_le_bytes());
    bytes[TYPE_AT..TYPE_AT + 2].copy_from_slice(&STREAM_TYPE.to_le_bytes());
    bytes[OP_AT..OP_AT + 2].copy_from_slice(&op.to_le_bytes());
    bytes[FLAGS_AT..FLAGS_AT + 4].copy_from_slice(&0_u32.to_le_bytes());
    bytes[ALLOCATION_AT..ALLOCATION_AT + 4].copy_from_slice(&GUEST_ALLOCATION.to_le_bytes());
    bytes.extend_from_slice(payload);
    bytes
}

fn parsed(bytes: &[u8]) -> Packet {
    Packet {
        src_port: word_at(bytes, SRC_PORT_AT),
        dst_port: word_at(bytes, DST_PORT_AT),
        op: half_at(bytes, OP_AT),
        payload: bytes[HEADER_BYTES..].to_vec(),
    }
}

fn clipboard_frame(text: &str) -> Vec<u8> {
    let mut frame = u32::try_from(text.len()).unwrap_or_default().to_le_bytes().to_vec();
    frame.extend_from_slice(text.as_bytes());
    frame
}

fn text_of(frame: &[u8]) -> String {
    String::from_utf8_lossy(&frame[LENGTH_BYTES..]).into_owned()
}

const GREETING: [u8; LENGTH_BYTES] = [0; LENGTH_BYTES];

struct Link<'a> {
    rig: &'a Rig,
}

impl Link<'_> {
    fn send(&self, src_port: u32, dst_port: u32, op: u16, payload: &[u8]) {
        let packet = guest_packet(src_port, dst_port, op, payload);
        self.rig.write(HEADER_AT, &packet[..HEADER_BYTES]);
        self.rig.write(PAYLOAD_AT, &packet[HEADER_BYTES..]);
        let length = u32::try_from(payload.len()).unwrap_or_default();
        with_machine(|machine| machine.vsock_send(HEADER_AT as u64, PAYLOAD_AT as u64, length));
    }

    fn packets(&self) -> Vec<Packet> {
        let mut taken = Vec::new();
        loop {
            let length = with_machine(|machine| machine.vsock_rx_len());
            let Ok(length) = usize::try_from(length) else { return taken };
            if length == 0 {
                return taken;
            }
            with_machine(|machine| machine.vsock_recv(RECEIVE_AT as u64, RECEIVE_ROOM));
            taken.push(parsed(&self.rig.read(RECEIVE_AT, length)));
        }
    }

    fn open(&self, src_port: u32) -> Vec<Packet> {
        self.send(src_port, CLIPBOARD_PORT, OP_REQUEST, &[]);
        self.packets()
    }

    fn write(&self, src_port: u32, payload: &[u8]) {
        self.send(src_port, CLIPBOARD_PORT, OP_DATA, payload);
    }

    fn hang_up(&self, src_port: u32) {
        self.send(src_port, CLIPBOARD_PORT, OP_RESET, &[]);
    }

    fn helper(&self) {
        self.open(HELPER_PORT);
        self.write(HELPER_PORT, &GREETING);
        self.packets();
    }
}

fn send_text(id: u32, text: &str) {
    with_machine(|machine| machine.clipboard_send(id, text));
}

fn linked() -> Result<Rig, String> {
    let rig = rig()?;
    with_machine(|machine| machine.vsock_init(u32::try_from(GUEST_CID).unwrap_or_default(), RECEIVE_ROOM));
    Ok(rig)
}

fn data_frames(packets: &[Packet]) -> Vec<&Packet> {
    packets.iter().filter(|packet| packet.op == OP_DATA).collect()
}

fn ends_connection(packets: &[Packet]) -> bool {
    packets.iter().any(|packet| packet.op == OP_SHUTDOWN || packet.op == OP_RESET)
}

fn answers_a_connection() -> Run {
    Box::pin(async {
        let rig = linked()?;
        let link = Link { rig: &rig };
        let packets = link.open(HELPER_PORT);
        let response = packets.first().ok_or("no answer")?;
        ensure_eq(
            &(response.op, response.src_port, response.dst_port),
            &(OP_RESPONSE, CLIPBOARD_PORT, HELPER_PORT),
            "the answer",
        )?;
        ensure(rig.raised().contains(&IRQ_VSOCK), || format!("the lines raised are {:?}", rig.raised()))
    })
}

fn resets_an_unlistened_port() -> Run {
    Box::pin(async {
        let rig = linked()?;
        let link = Link { rig: &rig };
        link.send(HELPER_PORT, CLIPBOARD_PORT + 1, OP_REQUEST, &[]);
        let packets = link.packets();
        ensure_eq(&packets.first().map(|packet| packet.op), &Some(OP_RESET), "the answer")
    })
}

fn writes_and_confirms() -> Run {
    Box::pin(async {
        let rig = linked()?;
        let link = Link { rig: &rig };
        link.helper();
        send_text(7, "hello");
        let packets = link.packets();
        let frames = data_frames(&packets);
        ensure_eq(
            &frames.first().map(|frame| text_of(&frame.payload)),
            &Some("hello".to_owned()),
            "the frame",
        )?;
        ensure_eq(&rig.sent(), &Vec::new(), "the answers before the confirmation")?;
        link.write(HELPER_PORT, &GREETING);
        ensure_eq(&rig.sent(), &vec![(7, String::new())], "the answers after the confirmation")
    })
}

fn holds_early_text() -> Run {
    Box::pin(async {
        let rig = linked()?;
        let link = Link { rig: &rig };
        send_text(1, "first");
        send_text(2, "second");
        ensure_eq(&rig.sent(), &vec![(1, String::new()), (2, String::new())], "the answers for held texts")?;
        link.open(HELPER_PORT);
        link.write(HELPER_PORT, &GREETING);
        let packets = link.packets();
        let texts: Vec<String> = data_frames(&packets).iter().map(|frame| text_of(&frame.payload)).collect();
        ensure_eq(&texts, &vec!["second".to_owned()], "the texts the first helper got")
    })
}

fn hands_text_to_the_page() -> Run {
    Box::pin(async {
        let rig = linked()?;
        let link = Link { rig: &rig };
        link.helper();
        link.write(HELPER_PORT, &clipboard_frame("from the desktop"));
        ensure_eq(&rig.texts(), &vec!["from the desktop".to_owned()], "the texts of the page")
    })
}

fn puts_pieces_together() -> Run {
    Box::pin(async {
        let rig = linked()?;
        let link = Link { rig: &rig };
        link.helper();
        let frame = clipboard_frame("in pieces");
        link.write(HELPER_PORT, &frame[..3]);
        ensure_eq(&rig.texts(), &Vec::new(), "the texts after the first piece")?;
        link.write(HELPER_PORT, &frame[3..]);
        ensure_eq(&rig.texts(), &vec!["in pieces".to_owned()], "the texts after the last piece")
    })
}

fn text_limit() -> Run {
    Box::pin(async {
        let rig = linked()?;
        let link = Link { rig: &rig };
        link.helper();
        send_text(3, &"a".repeat(MIB + 1));
        let sent = rig.sent();
        ensure_eq(&sent.first().map(|answer| answer.0), &Some(3), "the id of the refusal")?;
        ensure(sent.first().is_some_and(|answer| answer.1.contains("limit is 1048576")), || {
            format!("{sent:?}")
        })?;
        ensure_eq(&data_frames(&link.packets()).len(), &0, "the frames of a refused text")?;
        send_text(4, &"a".repeat(MIB));
        ensure_eq(&rig.sent().len(), &1, "the answers after a text at the limit")?;
        ensure(!data_frames(&link.packets()).is_empty(), || "a text at the limit was not written".to_owned())
    })
}

fn second_helper_takes_over() -> Run {
    Box::pin(async {
        let rig = linked()?;
        let link = Link { rig: &rig };
        link.helper();
        link.open(OTHER_PORT);
        link.write(OTHER_PORT, &GREETING);
        let answers: Vec<Packet> =
            link.packets().into_iter().filter(|packet| packet.dst_port == HELPER_PORT).collect();
        ensure(ends_connection(&answers), || format!("the old connection was not closed: {answers:?}"))?;
        send_text(5, "for the second");
        let packets = link.packets();
        let ports: Vec<u32> = data_frames(&packets).iter().map(|frame| frame.dst_port).collect();
        ensure_eq(&ports, &vec![OTHER_PORT], "the helpers that got the text")
    })
}

fn dead_owner_is_replaced() -> Run {
    Box::pin(async {
        let rig = linked()?;
        let link = Link { rig: &rig };
        link.helper();
        send_text(11, "waiting on the dead helper");
        link.packets();
        link.open(OTHER_PORT);
        link.write(OTHER_PORT, &GREETING);
        link.packets();
        ensure_eq(&rig.sent(), &vec![(11, String::new())], "the answers after the new helper greeted")?;
        send_text(12, "after the crash");
        let packets = link.packets();
        let frame = data_frames(&packets).first().map(|frame| (frame.dst_port, text_of(&frame.payload)));
        ensure_eq(&frame, &Some((OTHER_PORT, "after the crash".to_owned())), "the frame for the new helper")?;
        link.write(OTHER_PORT, &GREETING);
        ensure_eq(&rig.sent().last().cloned(), &Some((12, String::new())), "the last answer")?;
        link.write(OTHER_PORT, &clipboard_frame("from the new helper"));
        ensure_eq(&rig.texts(), &vec!["from the new helper".to_owned()], "the texts of the page")
    })
}

fn text_before_greeting() -> Run {
    Box::pin(async {
        let rig = linked()?;
        let link = Link { rig: &rig };
        link.open(HELPER_PORT);
        link.write(HELPER_PORT, &clipboard_frame("no greeting"));
        ensure(ends_connection(&link.packets()), || "the connection stayed open".to_owned())?;
        send_text(6, "kept");
        ensure_eq(&rig.sent(), &vec![(6, String::new())], "the answers")?;
        ensure_eq(&data_frames(&link.packets()).len(), &0, "the frames written")
    })
}

fn oversized_frame() -> Run {
    Box::pin(async {
        let rig = linked()?;
        let link = Link { rig: &rig };
        link.helper();
        let announced = u32::try_from(MIB + 1).unwrap_or_default().to_le_bytes();
        link.write(HELPER_PORT, &announced);
        ensure(rig.logs.borrow().iter().any(|line| line.starts_with("[clipboard] ")), || {
            format!("{:?}", rig.logs.borrow())
        })?;
        ensure(ends_connection(&link.packets()), || "the connection stayed open".to_owned())
    })
}

async fn pause(milliseconds: f64) {
    let (tag, elapsed) = request(|_| ());
    abi::schedule(milliseconds, tag, 0);
    elapsed.await;
}

fn unconfirmed_send_goes_on() -> Run {
    Box::pin(async {
        let rig = linked()?;
        let link = Link { rig: &rig };
        link.helper();
        send_text(8, "unconfirmed");
        link.packets();
        ensure_eq(&rig.sent(), &Vec::new(), "the answers at once")?;
        pause(APPLY_WAIT_MS + GRACE_MS).await;
        ensure_eq(&rig.sent(), &vec![(8, String::new())], "the answers after the wait")
    })
}

fn hang_up_releases_the_send() -> Run {
    Box::pin(async {
        let rig = linked()?;
        let link = Link { rig: &rig };
        link.helper();
        send_text(9, "bye");
        link.packets();
        link.hang_up(HELPER_PORT);
        ensure_eq(&rig.sent(), &vec![(9, String::new())], "the answers after the hang up")
    })
}

fn new_helper_after_hang_up() -> Run {
    Box::pin(async {
        let rig = linked()?;
        let link = Link { rig: &rig };
        link.helper();
        link.hang_up(HELPER_PORT);
        link.packets();
        link.open(OTHER_PORT);
        link.write(OTHER_PORT, &GREETING);
        link.packets();
        send_text(10, "to the second");
        let packets = link.packets();
        let ports: Vec<u32> = data_frames(&packets).iter().map(|frame| frame.dst_port).collect();
        ensure_eq(&ports, &vec![OTHER_PORT], "the helpers that got the text")
    })
}

fn reports_open_devices() -> Verdict {
    let rig = rig()?;
    with_machine(|machine| {
        machine.enable_input();
        machine.input_state(KEYBOARD_OPEN | TABLET_OPEN);
        machine.input_state(0);
    });
    ensure_eq(
        &rig.states.borrow().clone(),
        &vec![KEYBOARD_OPEN | TABLET_OPEN, 0],
        "the masks the page was told",
    )
}

fn event_at(rig: &Rig, index: usize) -> (u16, u16, u16, i32) {
    let bytes = rig.read(usize::try_from(EVENT_AT).unwrap_or_default() + index * EVENT_BYTES, EVENT_BYTES);
    (
        half_at(&bytes, 0),
        half_at(&bytes, 2),
        half_at(&bytes, 4),
        i32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
    )
}

fn key_reaches_the_guest() -> Verdict {
    let rig = rig()?;
    with_machine(|machine| {
        machine.enable_input();
        machine.input_state(KEYBOARD_OPEN);
        machine.input_command(InputCommand::Key { code: KEY_A, down: true });
    });
    ensure_eq(&rig.raised(), &vec![IRQ_INPUT], "the lines raised")?;
    let count = with_machine(|machine| machine.input_read(EVENT_AT, 8));
    ensure_eq(&count, &2, "the events read")?;
    ensure_eq(
        &event_at(&rig, 0),
        &(KEYBOARD_DEVICE, EV_KEY, u16::try_from(KEY_A).unwrap_or_default(), 1),
        "the key event",
    )?;
    ensure_eq(&event_at(&rig, 1), &(KEYBOARD_DEVICE, EV_SYN, 0, 0), "the sync report")?;
    ensure_eq(&with_machine(|machine| machine.input_read(EVENT_AT, 8)), &0, "the events left")
}

fn no_network() -> Verdict {
    let _rig = rig()?;
    ensure_eq(&with_machine(|machine| machine.net_init(0)), &NO_NETWORK, "the probe")?;
    ensure_eq(&with_machine(|machine| machine.net_send(0, FRAME_BYTES)), &FRAME_BYTES, "the send")?;
    ensure_eq(&with_machine(|machine| machine.net_rx_len()), &0, "the length waiting")?;
    ensure_eq(&with_machine(|machine| machine.net_recv(0, 0)), &0, "the receive")
}

fn no_screen() -> Verdict {
    let _rig = rig()?;
    ensure_eq(&with_machine(|machine| machine.screen().init(GPU_DEVICE)), &0, "the probe")?;
    ensure_eq(&with_machine(|machine| machine.screen().features(GPU_DEVICE)), &NO_FEATURES, "the features")?;
    ensure_eq(&with_machine(|machine| machine.screen().mode()), &None, "the mode")?;
    ensure_eq(&with_machine(|machine| machine.screen().serve(true, 0.0)), &FrameServed::NoScreen, "the frame")
}

const CYCLES: usize = 25;
const SOUND_OPEN: u32 = 1;
const SOUND_PREPARE: u32 = 2;
const SOUND_START: u32 = 3;
const SOUND_FORMAT_S16: u32 = 2;
const DISPLAY_WIDTH: f64 = 8.0;
const DISPLAY_HEIGHT: f64 = 4.0;
const SERVER: &str = "ws://localhost/wisp/";

fn one_machine() -> Result<(), String> {
    let memory = abi::new_memory(PAGES, false).map_err(abi::error_message_of)?;
    let ring = abi::new_shared_buffer(host_core::RING_BYTES);
    let mut machine = host_machine::Machine::new();
    machine.attach_own(OWN_MEMORY);
    machine.attach_guest(memory);
    machine.connect_host(Rc::new(|_, _| ()), Rc::new(|_, _| ()));
    machine.connect(Rc::new(|_| ()));
    machine.enable_input();
    machine.enable_sound(ring);
    machine.enable_clipboard(Rc::new(|_, _| ()), Rc::new(|_, _| ()));
    machine.enable_display(
        host_core::DisplaySize::rounded(DISPLAY_WIDTH, DISPLAY_HEIGHT),
        None,
        Rc::new(|_, _| ()),
    );
    machine.enable_network(vec![SERVER.to_owned()]);
    machine.vsock_init(u32::try_from(GUEST_CID).unwrap_or_default(), RECEIVE_ROOM);
    machine.input_state(KEYBOARD_OPEN);
    machine.sound_event(SOUND_OPEN, 0, 0, 0);
    machine.sound_event(SOUND_PREPARE, host_core::SOUND_RING_RATE_HZ, 2, SOUND_FORMAT_S16);
    machine.sound_event(SOUND_START, 0, 0, 0);
    machine.clipboard_send(1, "text");
    machine.close_links();
    drop(machine);
    abi::release(memory);
    abi::release(ring);
    Ok(())
}

fn machine_cycle() -> Verdict {
    one_machine()?;
    let before = abi::live_handles();
    for _ in 0..CYCLES {
        one_machine()?;
    }
    ensure_eq(&abi::live_handles(), &before, "the handles in use after the machines were torn down")
}

const ENODEV: i64 = -19;
const PCM_AT: u64 = 64;
const STEREO_CHANNELS: u32 = 2;
const PLAYED: [i16; 6] = [100, -100, 200, -200, 300, -300];

fn sound_through_the_machine() -> Verdict {
    let memory = abi::new_memory(PAGES, false).map_err(abi::error_message_of)?;
    let ring = abi::new_shared_buffer(host_core::RING_BYTES);
    ensure_eq(
        &with_machine(|machine| machine.sound_init()),
        &ENODEV,
        "the card of a machine without a ring",
    )?;
    with_machine(|machine| {
        machine.attach_own(OWN_MEMORY);
        machine.attach_guest(memory);
        machine.enable_sound(ring);
    });
    let reader = host_core::SoundRingReader::new(SharedRing::new(ring, OWN_MEMORY));
    reader.attach();
    let rate = i64::from(host_core::SOUND_RING_RATE_HZ);
    ensure_eq(&with_machine(|machine| machine.sound_init()), &rate, "the card of a machine with a ring")?;
    with_machine(|machine| {
        machine.sound_event(SOUND_OPEN, 0, 0, 0);
        machine.sound_event(SOUND_PREPARE, host_core::SOUND_RING_RATE_HZ, STEREO_CHANNELS, SOUND_FORMAT_S16);
        machine.sound_event(SOUND_START, 0, 0, 0);
    });
    let pcm: Vec<u8> = PLAYED.iter().flat_map(|sample| sample.to_le_bytes()).collect();
    abi::copy_from_memory(memory, usize::try_from(PCM_AT).unwrap_or_default(), OWN_MEMORY, &pcm);
    let length = u64::try_from(pcm.len()).unwrap_or_default();
    let queued = with_machine(|machine| machine.sound_write(PCM_AT, length));
    ensure(queued != 0, || "the guest sound was refused".to_owned())?;
    ensure_eq(&reader.take(PLAYED.len()), &PLAYED.to_vec(), "the samples the page reads")
}
