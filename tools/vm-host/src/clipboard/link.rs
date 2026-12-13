use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use host_core::{ClipboardError, Effect, Sending, SessionId};

use crate::log::Logger;
use crate::vm::VsockHandler;
use crate::vsock::{SESSION_PATIENCE, SessionReader, SessionWriter, VsockStream};

const APPLY_WAIT: Duration = Duration::from_secs(2);
const GREETING_PATIENCE: Duration = Duration::from_secs(10);

pub type TextListener = Arc<dyn Fn(&str) + Send + Sync>;
type Writer = Arc<dyn SessionWriter + Send + Sync>;

#[derive(Default)]
struct State {
    link: host_core::ClipboardLink,
    writers: HashMap<SessionId, Writer>,
    listeners: Vec<TextListener>,
}

pub struct ClipboardLink {
    state: Mutex<State>,
    applied: Condvar,
    log: Logger,
    apply_wait: Duration,
}

impl std::fmt::Debug for ClipboardLink {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ClipboardLink")
    }
}

impl ClipboardLink {
    #[must_use]
    pub fn new(log: Logger) -> Arc<Self> {
        Self::waiting(log, APPLY_WAIT)
    }

    fn waiting(log: Logger, apply_wait: Duration) -> Arc<Self> {
        Arc::new(Self { state: Mutex::default(), applied: Condvar::new(), log, apply_wait })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[must_use]
    pub fn handler(self: &Arc<Self>) -> VsockHandler {
        let link = self.clone();
        Arc::new(move |stream| link.adopt_stream(stream))
    }

    #[must_use]
    pub fn connected(&self) -> bool {
        self.state().link.connected()
    }

    pub fn on_text(&self, listener: impl Fn(&str) + Send + Sync + 'static) {
        self.state().listeners.push(Arc::new(listener));
    }

    pub fn send(&self, text: &str) -> Result<(), ClipboardError> {
        let (session, upto, frame, writer) = {
            let mut state = self.state();
            match state.link.send(text)? {
                Sending::Held => return Ok(()),
                Sending::Written { session, upto, frame } => {
                    let writer = state.writers.get(&session).cloned();
                    (session, upto, frame, writer)
                }
            }
        };
        let deadline = Instant::now() + self.apply_wait;
        if let Some(writer) = writer {
            writer.write_all_bytes(&frame, deadline).map_err(ClipboardError::NotSent)?;
        }
        self.wait_applied(session, upto, deadline)
    }

    fn wait_applied(&self, session: SessionId, upto: u64, deadline: Instant) -> Result<(), ClipboardError> {
        let mut state = self.state();
        while !state.link.is_applied(session, upto) {
            let wait = deadline.saturating_duration_since(Instant::now());
            if wait.is_zero() {
                return Err(ClipboardError::NotApplied);
            }
            state = self.applied.wait_timeout(state, wait).unwrap_or_else(PoisonError::into_inner).0;
        }
        Ok(())
    }

    fn adopt_stream(self: &Arc<Self>, stream: VsockStream) {
        let writer: Writer = Arc::new(stream.writer());
        self.adopt(stream, &writer);
    }

    fn adopt<R>(self: &Arc<Self>, reader: R, writer: &Writer)
    where
        R: SessionReader + Send + 'static,
    {
        let admitted = {
            let mut state = self.state();
            let session = state.link.admit();
            if let Some(session) = session {
                state.writers.insert(session, writer.clone());
            }
            session
        };
        let Some(session) = admitted else {
            self.log.line("[clipboard] too many connections, refusing one");
            writer.close();
            return;
        };
        let link = self.clone();
        thread::spawn(move || link.read(reader, session));
    }

    fn read<R: SessionReader>(&self, mut reader: R, session: SessionId) {
        loop {
            let greeted = self.state().link.is_greeted(session);
            let patience = if greeted { SESSION_PATIENCE } else { GREETING_PATIENCE };
            match reader.read_chunk(Instant::now() + patience) {
                Ok(Some(bytes)) => {
                    if !self.receive(session, &bytes) {
                        break;
                    }
                }
                Ok(None) | Err(_) => break,
            }
        }
        self.end(session);
    }

    fn receive(&self, session: SessionId, bytes: &[u8]) -> bool {
        let mut effects = Vec::new();
        let (alive, listeners) = {
            let mut state = self.state();
            let alive = state.link.receive(session, bytes, &mut effects);
            (alive, state.listeners.clone())
        };
        self.applied.notify_all();
        self.perform(effects, &listeners);
        alive
    }

    fn perform(&self, effects: Vec<Effect>, listeners: &[TextListener]) {
        for effect in effects {
            match effect {
                Effect::Write { session, bytes } => self.write(session, &bytes),
                Effect::Close { session } => {
                    let writer = self.state().writers.get(&session).cloned();
                    if let Some(writer) = writer {
                        writer.close();
                    }
                }
                Effect::Text(text) => listeners.iter().for_each(|listener| listener(&text)),
                Effect::Log(line) => self.log.line(&line),
            }
        }
    }

    fn write(&self, session: SessionId, bytes: &[u8]) {
        let writer = self.state().writers.get(&session).cloned();
        let Some(writer) = writer else { return };
        if let Err(error) = writer.write_all_bytes(bytes, Instant::now() + self.apply_wait) {
            self.log.line(&format!("[clipboard] {}", ClipboardError::NotSent(error)));
        }
    }

    fn end(&self, session: SessionId) {
        let mut state = self.state();
        state.link.end(session);
        state.writers.remove(&session);
        drop(state);
        self.applied.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};

    use host_core::encode_text_frame;

    use super::*;
    use crate::vsock::VsockError;

    const SHORT_APPLY_WAIT: Duration = Duration::from_millis(200);
    const DEADLINE: Duration = Duration::from_secs(10);
    const POLL: Duration = Duration::from_millis(5);
    const GREETING: [u8; 4] = [0, 0, 0, 0];

    struct Feed(Receiver<Vec<u8>>);

    impl SessionReader for Feed {
        fn read_chunk(&mut self, deadline: Instant) -> Result<Option<Vec<u8>>, VsockError> {
            match self.0.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(bytes) => Ok(Some(bytes)),
                Err(RecvTimeoutError::Timeout) => Err(VsockError::TimedOut),
                Err(RecvTimeoutError::Disconnected) => Ok(None),
            }
        }
    }

    #[derive(Clone, Default)]
    struct Recorded {
        frames: Arc<Mutex<Vec<Vec<u8>>>>,
        closed: Arc<Mutex<bool>>,
    }

    impl SessionWriter for Recorded {
        fn write_all_bytes(&self, bytes: &[u8], _: Instant) -> Result<(), VsockError> {
            self.frames.lock().unwrap().push(bytes.to_vec());
            Ok(())
        }

        fn close(&self) {
            *self.closed.lock().unwrap() = true;
        }
    }

    struct Peer {
        send: Sender<Vec<u8>>,
        wire: Recorded,
    }

    fn connect(link: &Arc<ClipboardLink>) -> Peer {
        let (send, receive) = channel();
        let wire = Recorded::default();
        let writer: Writer = Arc::new(wire.clone());
        link.adopt(Feed(receive), &writer);
        Peer { send, wire }
    }

    fn eventually(what: &str, mut condition: impl FnMut() -> bool) {
        let end = Instant::now() + DEADLINE;
        while !condition() {
            assert!(Instant::now() < end, "{what}");
            thread::sleep(POLL);
        }
    }

    fn link() -> Arc<ClipboardLink> {
        ClipboardLink::waiting(Logger::new(|_| {}), SHORT_APPLY_WAIT)
    }

    fn greeted(link: &Arc<ClipboardLink>) -> Peer {
        let peer = connect(link);
        peer.send.send(GREETING.to_vec()).unwrap();
        eventually("the helper is not connected", || link.connected());
        peer
    }

    fn greeted_without_waiting(link: &Arc<ClipboardLink>) -> Peer {
        let peer = connect(link);
        peer.send.send(GREETING.to_vec()).unwrap();
        peer
    }

    #[test]
    fn a_text_waits_for_the_helper_and_the_confirmation_ends_the_send() {
        let link = link();
        let helper = greeted(&link);
        let confirm = helper.send.clone();
        let wire = helper.wire.clone();
        let confirmer = thread::spawn(move || {
            eventually("nothing was sent", || !wire.frames.lock().unwrap().is_empty());
            confirm.send(GREETING.to_vec()).unwrap();
        });
        link.send("hi").unwrap();
        confirmer.join().unwrap();
        assert_eq!(helper.wire.frames.lock().unwrap().as_slice(), [encode_text_frame("hi").unwrap()]);
    }

    #[test]
    fn a_text_the_helper_never_confirms_is_a_typed_error() {
        let link = link();
        let _helper = greeted(&link);
        assert_eq!(link.send("hi"), Err(ClipboardError::NotApplied));
    }

    #[test]
    fn a_connection_that_greets_while_another_owns_the_link_replaces_it_and_the_old_one_is_closed() {
        let link = link();
        let owner = greeted(&link);
        let newcomer = greeted_without_waiting(&link);
        eventually("the old owner was not closed", || *owner.wire.closed.lock().unwrap());
        eventually("the newcomer does not own the link", || {
            link.send("for the new one").ok();
            !newcomer.wire.frames.lock().unwrap().is_empty()
        });
        assert!(owner.wire.frames.lock().unwrap().is_empty());
        assert!(!*newcomer.wire.closed.lock().unwrap());
    }

    #[test]
    fn text_sent_before_any_helper_connected_goes_to_the_first_helper() {
        let link = link();
        link.send("early").unwrap();
        let first = greeted(&link);
        eventually("the queued text did not arrive", || first.wire.frames.lock().unwrap().len() == 1);
    }

    #[test]
    fn an_owner_that_died_without_closing_is_replaced_and_text_flows_to_the_new_helper() {
        let link = link();
        let _dead = greeted(&link);
        let alive = greeted_without_waiting(&link);
        eventually("the new helper does not own the link", || {
            link.send("after the crash").ok();
            !alive.wire.frames.lock().unwrap().is_empty()
        });
        assert_eq!(alive.wire.frames.lock().unwrap()[0], encode_text_frame("after the crash").unwrap());
    }

    #[test]
    fn a_connection_that_starts_with_text_instead_of_the_greeting_is_closed() {
        let link = link();
        let peer = connect(&link);
        peer.send.send(encode_text_frame("hello").unwrap()).unwrap();
        eventually("the connection was not closed", || *peer.wire.closed.lock().unwrap());
        assert!(!link.connected());
    }

    #[test]
    fn a_new_helper_is_taken_once_the_owner_has_gone() {
        let link = link();
        let owner = greeted(&link);
        drop(owner.send);
        eventually("the owner is still connected", || !link.connected());
        let _next = greeted(&link);
    }

    #[test]
    fn text_from_the_helper_reaches_the_listeners() {
        let link = link();
        let heard = Arc::new(Mutex::new(Vec::new()));
        let sink = heard.clone();
        link.on_text(move |text| sink.lock().unwrap().push(text.to_owned()));
        let helper = greeted(&link);
        helper.send.send(encode_text_frame("from the guest").unwrap()).unwrap();
        eventually("no text arrived", || heard.lock().unwrap().len() == 1);
        assert_eq!(heard.lock().unwrap().as_slice(), ["from the guest"]);
    }

    #[test]
    fn more_connections_than_the_limit_are_refused_at_once() {
        let link = link();
        let held: Vec<Peer> = (0..host_core::MAX_CONNECTIONS).map(|_| connect(&link)).collect();
        let extra = connect(&link);
        assert!(*extra.wire.closed.lock().unwrap());
        assert!(held.iter().all(|peer| !*peer.wire.closed.lock().unwrap()));
    }
}
