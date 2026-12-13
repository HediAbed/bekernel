use std::{collections::HashMap, sync::Arc, time::Duration};

use axum::extract::ws::{CloseFrame, Message, Utf8Bytes, WebSocket, close_code};
use bytes::Bytes;
use tokio::{
    sync::{
        OwnedSemaphorePermit, Semaphore,
        mpsc::{self, error::TrySendError},
    },
    task::{AbortHandle, JoinSet},
    time::timeout,
};

use super::{
    Wisp, flow,
    frame::{CONTROL_STREAM_ID, CloseReason, Destination, Frame, FrameError, Packet, StreamId, StreamKind},
    resolver::Resolver,
    stream::{self, Queued, StreamContext},
};

pub const MAX_STREAMS_PER_CONNECTION: usize = 128;
const OUTBOUND_QUEUE_FRAMES: usize = 256;
const TEXT_FRAME_REASON: &str = "text frames are not supported";
const BUDGET_EXCEEDED_REASON: &str = "session byte budget exceeded";

#[derive(Debug)]
struct StreamEntry {
    kind: StreamKind,
    inbound: mpsc::Sender<Queued>,
    abort: AbortHandle,
}

#[derive(Debug)]
enum Step {
    Idle,
    Send(Message),
    Close(CloseFrame),
    Stop,
}

#[derive(Debug)]
struct Session {
    wisp: Arc<Wisp>,
    resolver: Resolver,
    budget: Arc<Semaphore>,
    streams: HashMap<StreamId, StreamEntry>,
    tasks: JoinSet<()>,
    outbound: mpsc::Sender<Bytes>,
}

pub async fn run(mut socket: WebSocket, wisp: Arc<Wisp>, _session_permit: OwnedSemaphorePermit) {
    let send_timeout = wisp.limits.send_timeout;
    let (outbound, mut queued) = mpsc::channel(OUTBOUND_QUEUE_FRAMES);
    let mut session = Session::new(wisp, outbound);
    let initial = Frame::credit(CONTROL_STREAM_ID, flow::credit_remaining(0)).encode();
    let mut step = Step::Send(Message::Binary(initial));
    while deliver(&mut socket, step, send_timeout).await {
        step = tokio::select! {
            incoming = socket.recv() => session.on_incoming(incoming),
            Some(frame) = queued.recv() => Step::Send(Message::Binary(frame)),
            Some(_) = session.tasks.join_next() => {
                session.reap_finished();
                Step::Idle
            },
        };
    }
}

async fn deliver(socket: &mut WebSocket, step: Step, send_timeout: Duration) -> bool {
    match step {
        Step::Idle => true,
        Step::Send(message) => sent(socket, message, send_timeout).await,
        Step::Close(frame) => {
            sent(socket, Message::Close(Some(frame)), send_timeout).await;
            false
        }
        Step::Stop => false,
    }
}

async fn sent(socket: &mut WebSocket, message: Message, send_timeout: Duration) -> bool {
    matches!(timeout(send_timeout, socket.send(message)).await, Ok(Ok(())))
}

impl Session {
    fn new(wisp: Arc<Wisp>, outbound: mpsc::Sender<Bytes>) -> Self {
        let resolver = Resolver::system(wisp.limits.session_lookups, Arc::clone(&wisp.lookups));
        let budget = Arc::new(Semaphore::new(wisp.limits.session_byte_budget));
        Self { wisp, resolver, budget, streams: HashMap::new(), tasks: JoinSet::new(), outbound }
    }

    fn on_incoming(&mut self, incoming: Option<Result<Message, axum::Error>>) -> Step {
        match incoming {
            Some(Ok(Message::Binary(bytes))) => self.on_frame(bytes),
            Some(Ok(Message::Text(_))) => Step::Close(close_frame(close_code::PROTOCOL, TEXT_FRAME_REASON)),
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => Step::Idle,
            Some(Ok(Message::Close(_)) | Err(_)) | None => Step::Stop,
        }
    }

    fn on_frame(&mut self, bytes: Bytes) -> Step {
        match Frame::decode(bytes) {
            Ok(frame) => self.dispatch(frame),
            Err(FrameError::InvalidConnect { stream_id }) => refuse(stream_id, CloseReason::InvalidInfo),
            Err(FrameError::UnknownType(_)) => Step::Idle,
            Err(error) => Step::Close(close_frame(close_code::PROTOCOL, &error.to_string())),
        }
    }

    fn dispatch(&mut self, frame: Frame) -> Step {
        let id = frame.stream_id;
        match frame.packet {
            Packet::Connect { kind, destination } => self.connect(id, kind, destination),
            Packet::Data(payload) => self.data(id, payload),
            Packet::Close(_) => {
                self.remove(id);
                Step::Idle
            }
            Packet::Continue { .. } => Step::Idle,
        }
    }

    fn connect(&mut self, id: StreamId, kind: StreamKind, destination: Destination) -> Step {
        self.reap_finished();
        if id == CONTROL_STREAM_ID {
            return refuse(id, CloseReason::InvalidInfo);
        }
        if self.streams.contains_key(&id) {
            self.remove(id);
            return refuse(id, CloseReason::InvalidInfo);
        }
        if self.streams.len() >= MAX_STREAMS_PER_CONNECTION {
            return refuse(id, CloseReason::Throttled);
        }
        self.open(id, kind, destination);
        Step::Idle
    }

    fn open(&mut self, id: StreamId, kind: StreamKind, destination: Destination) {
        let (inbound, receiver) = mpsc::channel(flow::INBOUND_CAPACITY_PACKETS);
        let context = StreamContext {
            id,
            wisp: Arc::clone(&self.wisp),
            resolver: self.resolver.clone(),
            outbound: self.outbound.clone(),
        };
        let abort = match kind {
            StreamKind::Tcp => self.tasks.spawn(stream::run_tcp(context, destination, receiver)),
            StreamKind::Udp => self.tasks.spawn(stream::run_udp(context, destination, receiver)),
        };
        self.streams.insert(id, StreamEntry { kind, inbound, abort });
    }

    fn data(&mut self, id: StreamId, payload: Bytes) -> Step {
        let Some(kind) = self.streams.get(&id).map(|entry| entry.kind) else {
            return Step::Idle;
        };
        let Some(budget) = self.reserve(payload.len()) else {
            return budget_exhausted(kind);
        };
        let Some(entry) = self.streams.get(&id) else {
            return Step::Idle;
        };
        match (entry.inbound.try_send(Queued::new(payload, budget)), kind) {
            (Err(TrySendError::Full(_)), StreamKind::Tcp) => {
                self.remove(id);
                refuse(id, CloseReason::Throttled)
            }
            _ => Step::Idle,
        }
    }

    fn reserve(&self, bytes: usize) -> Option<OwnedSemaphorePermit> {
        let wanted = u32::try_from(bytes).ok()?;
        Arc::clone(&self.budget).try_acquire_many_owned(wanted).ok()
    }

    fn remove(&mut self, id: StreamId) {
        if let Some(entry) = self.streams.remove(&id) {
            entry.abort.abort();
        }
    }

    fn reap_finished(&mut self) {
        self.streams.retain(|_, entry| !entry.abort.is_finished());
    }
}

fn budget_exhausted(kind: StreamKind) -> Step {
    match kind {
        StreamKind::Tcp => Step::Close(close_frame(close_code::POLICY, BUDGET_EXCEEDED_REASON)),
        StreamKind::Udp => Step::Idle,
    }
}

fn refuse(id: StreamId, reason: CloseReason) -> Step {
    Step::Send(Message::Binary(Frame::close(id, reason).encode()))
}

fn close_frame(code: u16, reason: &str) -> CloseFrame {
    CloseFrame { code, reason: Utf8Bytes::from(reason) }
}

#[cfg(test)]
mod tests {
    use std::future::pending;

    use super::*;
    use crate::wisp::limits::Limits;
    use egress_policy::Policy;

    const TEST_STREAM: StreamId = 7;
    const PACKET: &[u8] = b"packet";
    const WRITTEN_BEFORE_GRANT: usize = 64;
    const DISPATCHED_BEFORE_GRANT: usize = 70;

    struct SessionFixture {
        session: Session,
        receiver: mpsc::Receiver<Queued>,
    }

    fn fixture(kind: StreamKind, limits: Limits) -> SessionFixture {
        let (outbound, _frames) = mpsc::channel(OUTBOUND_QUEUE_FRAMES);
        let mut session = Session::new(Arc::new(Wisp::new(Policy::strict(), limits)), outbound);
        let (inbound, receiver) = mpsc::channel(flow::INBOUND_CAPACITY_PACKETS);
        let abort = session.tasks.spawn(pending());
        session.streams.insert(TEST_STREAM, StreamEntry { kind, inbound, abort });
        SessionFixture { session, receiver }
    }

    fn is_idle(step: &Step) -> bool {
        matches!(step, Step::Idle)
    }

    fn feed(session: &mut Session, packets: usize) -> Vec<Step> {
        (0..packets).map(|_| session.data(TEST_STREAM, Bytes::from_static(PACKET))).collect()
    }

    #[tokio::test]
    async fn packets_in_flight_when_a_grant_is_computed_do_not_overrun_the_stream() {
        let mut fixture = fixture(StreamKind::Tcp, Limits::DEFAULT);
        assert!(feed(&mut fixture.session, DISPATCHED_BEFORE_GRANT).iter().all(is_idle));
        for _ in 0..WRITTEN_BEFORE_GRANT {
            fixture.receiver.recv().await.unwrap();
        }
        let grant = usize::try_from(flow::credit_remaining(fixture.receiver.len())).unwrap();
        let in_flight = flow::STREAM_BUFFER_PACKETS - DISPATCHED_BEFORE_GRANT;
        let steps = feed(&mut fixture.session, in_flight + grant);
        assert!(steps.iter().all(is_idle), "a conforming client was throttled");
        assert!(fixture.session.streams.contains_key(&TEST_STREAM));
        assert_eq!(
            fixture.receiver.len(),
            DISPATCHED_BEFORE_GRANT - WRITTEN_BEFORE_GRANT + in_flight + grant
        );
    }

    #[tokio::test]
    async fn traffic_beyond_two_windows_still_closes_the_stream_with_throttled() {
        let mut fixture = fixture(StreamKind::Tcp, Limits::DEFAULT);
        assert!(feed(&mut fixture.session, flow::INBOUND_CAPACITY_PACKETS).iter().all(is_idle));
        let step = fixture.session.data(TEST_STREAM, Bytes::from_static(PACKET));
        let Step::Send(Message::Binary(frame)) = step else {
            panic!("expected a CLOSE frame");
        };
        assert_eq!(Frame::decode(frame), Ok(Frame::close(TEST_STREAM, CloseReason::Throttled)));
        assert!(!fixture.session.streams.contains_key(&TEST_STREAM));
    }

    #[tokio::test]
    async fn udp_datagrams_beyond_capacity_are_dropped_without_closing_anything() {
        let mut fixture = fixture(StreamKind::Udp, Limits::DEFAULT);
        let steps = feed(&mut fixture.session, flow::INBOUND_CAPACITY_PACKETS + 1);
        assert!(steps.iter().all(is_idle));
        assert!(fixture.session.streams.contains_key(&TEST_STREAM));
        assert_eq!(fixture.receiver.len(), flow::INBOUND_CAPACITY_PACKETS);
    }

    #[tokio::test]
    async fn tcp_data_beyond_the_session_byte_budget_ends_the_session() {
        let limits = Limits { session_byte_budget: PACKET.len() * 2, ..Limits::DEFAULT };
        let mut fixture = fixture(StreamKind::Tcp, limits);
        assert!(feed(&mut fixture.session, 2).iter().all(is_idle));
        let step = fixture.session.data(TEST_STREAM, Bytes::from_static(PACKET));
        assert!(matches!(step, Step::Close(CloseFrame { code: close_code::POLICY, .. })));
    }

    #[tokio::test]
    async fn byte_budget_is_returned_when_a_queued_packet_is_consumed() {
        let limits = Limits { session_byte_budget: PACKET.len(), ..Limits::DEFAULT };
        let mut fixture = fixture(StreamKind::Tcp, limits);
        assert!(is_idle(&fixture.session.data(TEST_STREAM, Bytes::from_static(PACKET))));
        drop(fixture.receiver.recv().await.unwrap());
        assert!(is_idle(&fixture.session.data(TEST_STREAM, Bytes::from_static(PACKET))));
    }

    #[tokio::test]
    async fn udp_datagram_beyond_the_session_byte_budget_is_dropped() {
        let limits = Limits { session_byte_budget: PACKET.len(), ..Limits::DEFAULT };
        let mut fixture = fixture(StreamKind::Udp, limits);
        assert!(feed(&mut fixture.session, 3).iter().all(is_idle));
        assert_eq!(fixture.receiver.len(), 1);
    }

    #[tokio::test]
    async fn finished_streams_are_reaped_as_soon_as_their_task_completes() {
        let (outbound, _frames) = mpsc::channel(OUTBOUND_QUEUE_FRAMES);
        let mut session = Session::new(Arc::new(Wisp::new(Policy::strict(), Limits::DEFAULT)), outbound);
        let (inbound, _receiver) = mpsc::channel(1);
        let abort = session.tasks.spawn(async {});
        session.streams.insert(TEST_STREAM, StreamEntry { kind: StreamKind::Tcp, inbound, abort });
        assert!(session.tasks.join_next().await.is_some());
        session.reap_finished();
        assert!(session.streams.is_empty());
    }
}
