use std::cell::RefCell;
use std::rc::Rc;

use host_browser::js::{self, Js, OWN_MEMORY};
use host_browser::{BrowserNet, BrowserPlatform, SharedFrames, SharedRing, SocketEvent, abi, request};
use host_core::{NetPlatform, RING_BYTES, SOUND_RING_RATE_HZ, SoundPort, SoundRingReader, SoundRingWriter};

use crate::harness::{Case, Run, Verdict, asynchronous, ensure, ensure_eq, sync};

const EVENT_OPEN: u32 = 1;
const EVENT_PREPARE: u32 = 2;
const EVENT_START: u32 = 3;
const FORMAT_S16: u32 = 2;
const STEREO: u32 = 2;
const FOUR_GIB_PAGES: u32 = 65536;
const PAGE_BYTES: u64 = 65536;
const FRAME_BYTES: u64 = 4;
const TWO_FRAMES: u64 = 2 * FRAME_BYTES;
const NOTHING_QUEUED: i64 = 0;
const FRAME_HEADER_BYTES: usize = 64;
const FRAME_SLOTS: usize = 3;
const CAPACITY: usize = 8 * 4 * 4;
const WISP_PATH: &str = "/wisp/";
const SOCKET_URL_PREFIX: &str = "ws://";
const HOST: &str = "host";
const LOCATION: &str = "location";
const CONNECTION: u32 = 1;
const WISP_PORT: u16 = 80;
const WISP_HOST: &str = "example.test";
const CONTINUE_PACKET: u8 = 3;
const WAIT_MS: f64 = 5_000.0;
const POLL_MS: f64 = 5.0;

pub fn cases() -> Vec<Case> {
    vec![
        sync("reads guest memory up to the last byte of four gibibytes", four_gibibytes),
        sync("gives the page a frame buffer in shared memory with a header and three slots", shared_frames),
        asynchronous(
            "opens a socket to the server, hands up what the server sends and reports it when the socket is closed",
            socket_to_the_server,
        ),
    ]
}

fn stereo(frames: [[i16; 2]; 2]) -> Vec<u8> {
    frames.iter().flatten().flat_map(|sample| sample.to_le_bytes()).collect()
}

fn four_gibibytes() -> Verdict {
    let platform = Rc::new(BrowserPlatform::default());
    platform.attach_own(OWN_MEMORY);
    let guest = abi::new_memory(FOUR_GIB_PAGES, false).map_err(abi::error_message_of)?;
    platform.attach_guest(guest);
    let ring = abi::new_shared_buffer(RING_BYTES);
    let memory = SharedRing::new(ring, OWN_MEMORY);
    let reader = SoundRingReader::new(memory);
    reader.attach();
    let mut port = SoundPort::new(SoundRingWriter::new(memory));
    port.event(EVENT_OPEN, 0, 0, 0);
    port.event(EVENT_PREPARE, SOUND_RING_RATE_HZ, STEREO, FORMAT_S16);
    port.event(EVENT_START, 0, 0, 0);
    let last = u64::from(FOUR_GIB_PAGES) * PAGE_BYTES - TWO_FRAMES;
    host_core::Guest::store(&*platform, last, &stereo([[7, -7], [8, -8]]));
    let mut host = platform.host(None);
    ensure(port.write(&mut host, last, TWO_FRAMES) != NOTHING_QUEUED, || {
        "the last bytes were refused".to_owned()
    })?;
    ensure_eq(&reader.take(2), &vec![7, -7, 8, -8], "the frames at the end of memory")?;
    ensure_eq(&port.write(&mut host, last + 1, TWO_FRAMES), &NOTHING_QUEUED, "a read that leaves memory")
}

fn shared_frames() -> Verdict {
    let frames = SharedFrames::allocate(OWN_MEMORY, FRAME_HEADER_BYTES + FRAME_SLOTS * CAPACITY);
    ensure(frames.handle().instance_of("SharedArrayBuffer"), || "the frame buffer is not shared".to_owned())?;
    ensure_eq(
        &abi::length_of(frames.handle()),
        &((FRAME_HEADER_BYTES + FRAME_SLOTS * CAPACITY) as u64),
        "the size of the frame buffer",
    )
}

fn server_url() -> Result<String, String> {
    let host = js::global(LOCATION).get(HOST).map_err(|error| error.text())?.text();
    Ok(format!("{SOCKET_URL_PREFIX}{host}{WISP_PATH}"))
}

async fn until(
    events: &Rc<RefCell<Vec<SocketEvent>>>,
    wanted: impl Fn(&SocketEvent) -> bool,
) -> Result<(), String> {
    let deadline = abi::monotonic() + WAIT_MS;
    while !events.borrow().iter().any(&wanted) {
        ensure(abi::monotonic() < deadline, || format!("only {:?} arrived", events.borrow()))?;
        let (tag, elapsed) = request(|_| ());
        abi::schedule(POLL_MS, tag, 0);
        elapsed.await;
    }
    Ok(())
}

fn socket_to_the_server() -> Run {
    Box::pin(async {
        let platform = Rc::new(BrowserPlatform::default());
        platform.attach_own(OWN_MEMORY);
        let events = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&events);
        let mut net = BrowserNet::new(
            &platform,
            vec![server_url()?],
            Rc::new(move |_, event| sink.borrow_mut().push(event)),
        );
        net.tcp_connect(CONNECTION, WISP_HOST, WISP_PORT);
        until(
            &events,
            |event| matches!(event, SocketEvent::Message(bytes) if bytes.first() == Some(&CONTINUE_PACKET)),
        )
        .await?;
        net.destroy_sockets();
        until(&events, |event| *event == SocketEvent::Closed).await
    })
}
