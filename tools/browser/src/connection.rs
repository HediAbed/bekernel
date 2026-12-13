use std::collections::HashMap;
use std::fmt;
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};
use tungstenite::protocol::Role;
use tungstenite::{Message, WebSocket};

use crate::error::{BrowserError, Outcome};

pub const CALL_DEADLINE: Duration = Duration::from_secs(30);
const FIRST_ID: u64 = 1;
const SETUP_DEADLINE: Duration = Duration::from_secs(10);
const ENDPOINT_SCHEME: &str = "ws://";
const PATH_SEPARATOR: char = '/';
const CLOSED_REASON: &str = "the browser closed its debugging connection";
const FAILED_REASON: &str = "the browser's debugging connection failed";

#[derive(Debug, Clone)]
pub struct Event {
    pub method: String,
    pub params: Value,
}

pub type Listener = Arc<dyn Fn(&Event) + Send + Sync>;

pub fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Waiting {
    method: String,
    reply: Sender<Outcome<Value>>,
}

#[derive(Default)]
struct State {
    pending: Mutex<HashMap<u64, Waiting>>,
    listeners: Mutex<HashMap<Option<String>, Vec<Listener>>>,
    lost: Mutex<Option<String>>,
}

impl fmt::Debug for State {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("State").finish_non_exhaustive()
    }
}

impl State {
    fn abandon(&self, reason: &str) {
        *locked(&self.lost) = Some(reason.to_owned());
        let waiting: Vec<Waiting> = locked(&self.pending).drain().map(|(_, waiting)| waiting).collect();
        for waiting in waiting {
            let _ = waiting.reply.send(Err(BrowserError::ConnectionLost(reason.to_owned())));
        }
    }

    fn answer(&self, id: u64, message: &Value) {
        let Some(waiting) = locked(&self.pending).remove(&id) else { return };
        let outcome = match message.get("error") {
            Some(error) => Err(BrowserError::Call {
                method: waiting.method.clone(),
                message: error.get("message").and_then(Value::as_str).unwrap_or_default().to_owned(),
            }),
            None => Ok(message.get("result").cloned().unwrap_or(Value::Null)),
        };
        let _ = waiting.reply.send(outcome);
    }

    fn announce(&self, message: &Value) {
        let Some(method) = message.get("method").and_then(Value::as_str) else { return };
        let session = message.get("sessionId").and_then(Value::as_str).map(str::to_owned);
        let event = Event {
            method: method.to_owned(),
            params: message.get("params").cloned().unwrap_or(Value::Null),
        };
        let listeners = locked(&self.listeners).get(&session).cloned().unwrap_or_default();
        for listener in listeners {
            listener(&event);
        }
    }

    fn receive(&self, text: &str) -> Outcome<()> {
        let message: Value =
            serde_json::from_str(text).map_err(|error| BrowserError::Protocol(error.to_string()))?;
        match message.get("id").and_then(Value::as_u64) {
            Some(id) => self.answer(id, &message),
            None => self.announce(&message),
        }
        Ok(())
    }
}

struct ReadHalf {
    stream: TcpStream,
    handshaking: Arc<AtomicBool>,
}

impl Read for ReadHalf {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.stream.read(buffer)
    }
}

impl Write for ReadHalf {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        if self.handshaking.load(Ordering::Acquire) { self.stream.write(buffer) } else { Ok(buffer.len()) }
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.handshaking.load(Ordering::Acquire) { self.stream.flush() } else { Ok(()) }
    }
}

type SharedWriter = Arc<Mutex<WebSocket<TcpStream>>>;

fn read_until_closed(mut socket: WebSocket<ReadHalf>, state: &State, writer: &SharedWriter) {
    let reason = loop {
        match socket.read() {
            Ok(Message::Text(text)) => {
                if let Err(error) = state.receive(text.as_str()) {
                    break error.to_string();
                }
            }
            Ok(Message::Ping(payload)) => {
                if locked(writer).send(Message::Pong(payload)).is_err() {
                    break FAILED_REASON.to_owned();
                }
            }
            Ok(Message::Close(_)) => break CLOSED_REASON.to_owned(),
            Ok(_) => {}
            Err(_) => break FAILED_REASON.to_owned(),
        }
    };
    state.abandon(&reason);
}

#[derive(Debug)]
pub struct Pending {
    id: u64,
    method: String,
    receiver: Receiver<Outcome<Value>>,
    state: Arc<State>,
    deadline: Duration,
    finish: Option<fn(Value) -> Outcome<Value>>,
}

impl Pending {
    #[must_use]
    pub fn with_deadline(mut self, deadline: Duration) -> Self {
        self.deadline = deadline;
        self
    }

    pub fn wait(self) -> Outcome<Value> {
        match self.receiver.recv_timeout(self.deadline) {
            Ok(reply) => match self.finish {
                Some(finish) => reply.and_then(finish),
                None => reply,
            },
            Err(RecvTimeoutError::Timeout) => {
                locked(&self.state.pending).remove(&self.id);
                Err(BrowserError::CallTimedOut { method: self.method })
            }
            Err(RecvTimeoutError::Disconnected) => {
                Err(BrowserError::ConnectionLost(CLOSED_REASON.to_owned()))
            }
        }
    }
}

pub struct Connection {
    writer: SharedWriter,
    state: Arc<State>,
    next_id: AtomicU64,
}

impl fmt::Debug for Connection {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Connection").finish_non_exhaustive()
    }
}

fn connect_error(error: impl fmt::Display) -> BrowserError {
    BrowserError::Connect(error.to_string())
}

fn authority_of(endpoint: &str) -> Outcome<&str> {
    let rest = endpoint
        .strip_prefix(ENDPOINT_SCHEME)
        .ok_or_else(|| BrowserError::Connect(format!("{endpoint} is not a ws:// address")))?;
    Ok(rest.split(PATH_SEPARATOR).next().unwrap_or(rest))
}

fn handshake_stream(endpoint: &str, deadline: Duration) -> Outcome<TcpStream> {
    let address = authority_of(endpoint)?
        .to_socket_addrs()
        .map_err(connect_error)?
        .next()
        .ok_or_else(|| BrowserError::Connect(format!("{endpoint} names no address")))?;
    let stream = TcpStream::connect_timeout(&address, deadline).map_err(connect_error)?;
    stream.set_nodelay(true).map_err(connect_error)?;
    stream.set_read_timeout(Some(deadline)).map_err(connect_error)?;
    stream.set_write_timeout(Some(deadline)).map_err(connect_error)?;
    Ok(stream)
}

impl Connection {
    pub fn connect(endpoint: &str) -> Outcome<Arc<Self>> {
        Self::connect_within(endpoint, SETUP_DEADLINE)
    }

    pub fn connect_within(endpoint: &str, deadline: Duration) -> Outcome<Arc<Self>> {
        let stream = handshake_stream(endpoint, deadline)?;
        let handshaking = Arc::new(AtomicBool::new(true));
        let half = ReadHalf {
            stream: stream.try_clone().map_err(connect_error)?,
            handshaking: Arc::clone(&handshaking),
        };
        let (reader, _) = tungstenite::client(endpoint, half).map_err(connect_error)?;
        handshaking.store(false, Ordering::Release);
        stream.set_read_timeout(None).map_err(connect_error)?;
        stream.set_write_timeout(None).map_err(connect_error)?;
        let writer = Arc::new(Mutex::new(WebSocket::from_raw_socket(stream, Role::Client, None)));
        let state = Arc::new(State::default());
        let (reading, answering) = (Arc::clone(&state), Arc::clone(&writer));
        thread::spawn(move || read_until_closed(reader, &reading, &answering));
        Ok(Arc::new(Self { writer, state, next_id: AtomicU64::new(FIRST_ID) }))
    }

    pub fn start_with(
        &self,
        method: &str,
        params: Value,
        session: Option<&str>,
        finish: Option<fn(Value) -> Outcome<Value>>,
    ) -> Outcome<Pending> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (reply, receiver) = mpsc::channel();
        locked(&self.state.pending).insert(id, Waiting { method: method.to_owned(), reply });
        let pending = Pending {
            id,
            method: method.to_owned(),
            receiver,
            state: Arc::clone(&self.state),
            deadline: CALL_DEADLINE,
            finish,
        };
        if let Some(reason) = locked(&self.state.lost).clone() {
            locked(&self.state.pending).remove(&id);
            return Err(BrowserError::ConnectionLost(reason));
        }
        let mut message = json!({ "id": id, "method": method });
        message["params"] = params;
        if let Some(session) = session {
            message["sessionId"] = json!(session);
        }
        if let Err(error) = locked(&self.writer).send(Message::text(message.to_string())) {
            locked(&self.state.pending).remove(&id);
            return Err(BrowserError::ConnectionLost(error.to_string()));
        }
        Ok(pending)
    }

    pub fn start(&self, method: &str, params: Value, session: Option<&str>) -> Outcome<Pending> {
        self.start_with(method, params, session, None)
    }

    pub fn send(&self, method: &str, params: Value, session: Option<&str>) -> Outcome<Value> {
        self.start(method, params, session)?.wait()
    }

    pub fn post(&self, method: &str, params: Value, session: Option<&str>) -> Outcome<()> {
        self.start(method, params, session).map(drop)
    }

    pub fn listen(&self, session: Option<&str>, listener: Listener) {
        locked(&self.state.listeners).entry(session.map(str::to_owned)).or_default().push(listener);
    }

    pub fn close(&self) {
        let mut writer = locked(&self.writer);
        let _ = writer.close(None);
        let _ = writer.get_ref().shutdown(Shutdown::Both);
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use super::*;

    const WAIT: Duration = Duration::from_millis(100);

    fn serve(handler: impl FnOnce(WebSocket<TcpStream>) + Send + 'static) -> String {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            handler(tungstenite::accept(stream).unwrap());
        });
        format!("ws://{address}/devtools/browser/test")
    }

    fn next_request(socket: &mut WebSocket<TcpStream>) -> Value {
        serde_json::from_str(socket.read().unwrap().to_text().unwrap()).unwrap()
    }

    fn reply(socket: &mut WebSocket<TcpStream>, message: &Value) {
        socket.send(Message::text(message.to_string())).unwrap();
    }

    #[test]
    fn a_call_returns_the_result_the_browser_answers_with() {
        let endpoint = serve(|mut socket| {
            let request = next_request(&mut socket);
            assert_eq!(request["method"], "Page.enable");
            assert_eq!(request["sessionId"], "S1");
            reply(&mut socket, &json!({ "id": request["id"], "result": { "ready": true } }));
            let _ = socket.read();
        });
        let connection = Connection::connect(&endpoint).unwrap();
        let result = connection.send("Page.enable", json!({}), Some("S1")).unwrap();
        assert_eq!(result, json!({ "ready": true }));
    }

    #[test]
    fn an_error_answer_names_the_method_and_carries_the_message() {
        let endpoint = serve(|mut socket| {
            let request = next_request(&mut socket);
            reply(&mut socket, &json!({ "id": request["id"], "error": { "message": "no such target" } }));
            let _ = socket.read();
        });
        let error =
            Connection::connect(&endpoint).unwrap().send("Target.closeTarget", json!({}), None).unwrap_err();
        assert_eq!(error.to_string(), "Target.closeTarget: no such target");
    }

    #[test]
    fn events_reach_only_the_listeners_of_their_session_before_the_answer_that_follows() {
        let endpoint = serve(|mut socket| {
            let request = next_request(&mut socket);
            reply(&mut socket, &json!({ "method": "A.seen", "params": { "n": 1 }, "sessionId": "S1" }));
            reply(&mut socket, &json!({ "method": "A.other", "params": {}, "sessionId": "S2" }));
            reply(&mut socket, &json!({ "id": request["id"], "result": {} }));
            let _ = socket.read();
        });
        let connection = Connection::connect(&endpoint).unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&seen);
        connection.listen(
            Some("S1"),
            Arc::new(move |event: &Event| {
                locked(&recorded).push((event.method.clone(), event.params.clone()));
            }),
        );
        connection.send("Runtime.enable", json!({}), Some("S1")).unwrap();
        assert_eq!(*locked(&seen), vec![("A.seen".to_owned(), json!({ "n": 1 }))]);
    }

    #[test]
    fn a_connection_the_browser_closes_fails_the_call_that_waits() {
        let endpoint = serve(|mut socket| {
            let _ = next_request(&mut socket);
            let _ = socket.close(None);
            let _ = socket.flush();
        });
        let connection = Connection::connect(&endpoint).unwrap();
        let error = connection.send("Page.enable", json!({}), None).unwrap_err();
        assert!(matches!(error, BrowserError::ConnectionLost(_)), "{error}");
        let later = connection.send("Page.enable", json!({}), None).unwrap_err();
        assert!(matches!(later, BrowserError::ConnectionLost(_)), "{later}");
    }

    #[test]
    fn a_call_the_browser_never_answers_times_out() {
        let endpoint = serve(|mut socket| {
            let _ = next_request(&mut socket);
            thread::sleep(Duration::from_secs(1));
        });
        let connection = Connection::connect(&endpoint).unwrap();
        let pending = connection.start("Page.enable", json!({}), None).unwrap().with_deadline(WAIT);
        let error = pending.wait().unwrap_err();
        assert_eq!(error.to_string(), "Page.enable: the browser did not answer in time");
    }

    #[test]
    fn a_message_without_a_method_or_an_id_is_ignored_and_the_connection_goes_on() {
        let endpoint = serve(|mut socket| {
            let request = next_request(&mut socket);
            reply(&mut socket, &json!({ "unexpected": true }));
            reply(&mut socket, &json!({ "id": request["id"], "result": { "still": "open" } }));
            let _ = socket.read();
        });
        let connection = Connection::connect(&endpoint).unwrap();
        let result = connection.send("Page.enable", json!({}), None).unwrap();
        assert_eq!(result, json!({ "still": "open" }));
    }

    #[test]
    fn a_ping_from_the_browser_is_answered_through_the_writer() {
        let (answered, pong) = mpsc::channel();
        let endpoint = serve(move |mut socket| {
            let request = next_request(&mut socket);
            socket.send(Message::Ping(vec![7, 8].into())).unwrap();
            reply(&mut socket, &json!({ "id": request["id"], "result": {} }));
            while let Ok(message) = socket.read() {
                if let Message::Pong(payload) = message {
                    answered.send(payload.to_vec()).unwrap();
                    return;
                }
            }
        });
        let connection = Connection::connect(&endpoint).unwrap();
        connection.send("Page.enable", json!({}), None).unwrap();
        assert_eq!(pong.recv_timeout(Duration::from_secs(5)).unwrap(), vec![7, 8]);
    }

    #[test]
    fn a_browser_that_never_finishes_the_handshake_fails_the_connection_within_its_deadline() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let started = std::time::Instant::now();
        let error = Connection::connect_within(&format!("ws://{address}/devtools"), WAIT).unwrap_err();
        assert!(matches!(error, BrowserError::Connect(_)), "{error}");
        assert!(started.elapsed() < Duration::from_secs(5));
        drop(listener);
    }

    #[test]
    fn an_address_that_is_not_a_websocket_address_is_refused() {
        assert!(matches!(Connection::connect("http://127.0.0.1:1/"), Err(BrowserError::Connect(_))));
    }
}
