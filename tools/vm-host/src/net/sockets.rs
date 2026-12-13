use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use device_net_stack::{CloseCause, ConnId, FlowId, LookupResult, Token};
use host_core::NetEvent;

use super::egress::Egress;
use crate::events::{HostEvent, Remote};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const READ_CHUNK_BYTES: usize = 64 * 1024;
const TOO_MANY_THREADS: &str = "too many concurrent connections";
const TOO_MANY_LOOKUPS: &str = "too many concurrent lookups";
const IN_FLIGHT_LIMIT_BYTES: usize = 256 * 1024;
const GATE_RECHECK: Duration = Duration::from_millis(100);
const UDP_POLL: Duration = Duration::from_millis(250);
const UDP_DATAGRAM_BYTES: usize = 65536;
const NOT_FOUND_MARKERS: [&str; 2] = ["not known", "No address associated"];

fn post(remote: &Remote, event: NetEvent) -> bool {
    remote.send(HostEvent::Net(event)).is_ok()
}

#[derive(Debug, Default)]
struct ReadGate {
    paused: Mutex<bool>,
    in_flight: AtomicUsize,
    changed: Condvar,
}

impl ReadGate {
    fn set(&self, paused: bool) {
        *self.paused.lock().unwrap_or_else(PoisonError::into_inner) = paused;
        self.changed.notify_all();
    }

    fn wait_open(&self, cancelled: &AtomicBool) {
        let mut paused = self.paused.lock().unwrap_or_else(PoisonError::into_inner);
        while (*paused || self.in_flight.load(Ordering::SeqCst) >= IN_FLIGHT_LIMIT_BYTES)
            && !cancelled.load(Ordering::SeqCst)
        {
            paused =
                self.changed.wait_timeout(paused, GATE_RECHECK).unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    fn posted(&self, bytes: usize) {
        self.in_flight.fetch_add(bytes, Ordering::SeqCst);
    }

    fn consumed(&self, bytes: usize) {
        self.in_flight.fetch_sub(bytes, Ordering::SeqCst);
        self.changed.notify_all();
    }
}

#[derive(Debug)]
enum Command {
    Write(Vec<u8>),
    End,
}

#[derive(Debug, Default)]
struct Progress {
    read_done: AtomicBool,
    write_done: AtomicBool,
    closed: AtomicBool,
    cancelled: AtomicBool,
}

impl Progress {
    fn close(&self, remote: &Remote, id: ConnId, error: Option<String>) {
        if !self.cancelled.load(Ordering::SeqCst) && !self.closed.swap(true, Ordering::SeqCst) {
            post(remote, NetEvent::TcpClosed(id, error));
        }
    }

    fn close_if_finished(&self, remote: &Remote, id: ConnId) {
        if self.read_done.load(Ordering::SeqCst) && self.write_done.load(Ordering::SeqCst) {
            self.close(remote, id, None);
        }
    }
}

#[derive(Debug)]
pub struct TcpLink {
    commands: Sender<Command>,
    buffered: Arc<AtomicUsize>,
    gate: Arc<ReadGate>,
    progress: Arc<Progress>,
    stream: Arc<Mutex<Option<TcpStream>>>,
}

struct Reader {
    stream: TcpStream,
    id: ConnId,
    remote: Remote,
    gate: Arc<ReadGate>,
    progress: Arc<Progress>,
}

impl Reader {
    fn run(mut self) {
        let mut chunk = vec![0; READ_CHUNK_BYTES];
        loop {
            self.gate.wait_open(&self.progress.cancelled);
            if self.progress.cancelled.load(Ordering::SeqCst) {
                return;
            }
            match self.stream.read(&mut chunk) {
                Ok(0) => {
                    self.progress.read_done.store(true, Ordering::SeqCst);
                    post(&self.remote, NetEvent::TcpRemoteEnd(self.id));
                    self.progress.close_if_finished(&self.remote, self.id);
                    return;
                }
                Ok(count) => {
                    self.gate.posted(count);
                    if !post(&self.remote, NetEvent::TcpData(self.id, chunk[..count].to_vec())) {
                        return;
                    }
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => {
                    self.progress.close(&self.remote, self.id, Some(error.to_string()));
                    return;
                }
            }
        }
    }
}

struct Writer {
    stream: TcpStream,
    id: ConnId,
    remote: Remote,
    commands: Receiver<Command>,
    buffered: Arc<AtomicUsize>,
    progress: Arc<Progress>,
}

impl Writer {
    fn run(mut self) {
        while let Ok(command) = self.commands.recv() {
            match command {
                Command::Write(bytes) => {
                    if let Err(error) = self.stream.write_all(&bytes) {
                        self.progress.close(&self.remote, self.id, Some(error.to_string()));
                        return;
                    }
                    let left = self.buffered.fetch_sub(bytes.len(), Ordering::SeqCst) - bytes.len();
                    if left == 0 {
                        post(&self.remote, NetEvent::TcpDrained(self.id));
                    }
                }
                Command::End => {
                    let _ = self.stream.shutdown(Shutdown::Write);
                    self.progress.write_done.store(true, Ordering::SeqCst);
                    self.progress.close_if_finished(&self.remote, self.id);
                    return;
                }
            }
        }
    }
}

fn open(egress: &Egress, host: &str, port: u16) -> std::io::Result<TcpStream> {
    let stream = TcpStream::connect_timeout(&egress.resolve(host, port)?, CONNECT_TIMEOUT)?;
    stream.set_nodelay(true)?;
    Ok(stream)
}

struct Parts {
    commands: Receiver<Command>,
    buffered: Arc<AtomicUsize>,
    gate: Arc<ReadGate>,
    progress: Arc<Progress>,
    shared: Arc<Mutex<Option<TcpStream>>>,
    egress: Egress,
}

fn serve(host: &str, port: u16, id: ConnId, remote: Remote, parts: Parts) {
    let Parts { commands, buffered, gate, progress, shared, egress } = parts;
    let stream = match open(&egress, host, port) {
        Ok(stream) => stream,
        Err(error) => {
            progress.close(&remote, id, Some(error.to_string()));
            return;
        }
    };
    let (Ok(reading), Ok(registered)) = (stream.try_clone(), stream.try_clone()) else {
        progress.close(&remote, id, Some("the socket cannot be shared between threads".to_owned()));
        return;
    };
    *shared.lock().unwrap_or_else(PoisonError::into_inner) = Some(registered);
    if progress.cancelled.load(Ordering::SeqCst) {
        let _ = stream.shutdown(Shutdown::Both);
        return;
    }
    post(&remote, NetEvent::TcpConnected(id));
    let reader = Reader { stream: reading, id, remote: remote.clone(), gate, progress: progress.clone() };
    if !egress.spawn(move || reader.run()) {
        progress.close(&remote, id, Some(TOO_MANY_THREADS.to_owned()));
        return;
    }
    Writer { stream, id, remote, commands, buffered, progress }.run();
}

impl Drop for TcpLink {
    fn drop(&mut self) {
        self.destroy();
    }
}

impl TcpLink {
    pub fn connect(id: ConnId, host: &str, port: u16, remote: &Remote, egress: &Egress) -> Self {
        let (commands, receiver) = channel();
        let link = Self {
            commands,
            buffered: Arc::default(),
            gate: Arc::default(),
            progress: Arc::default(),
            stream: Arc::default(),
        };
        let parts = Parts {
            commands: receiver,
            buffered: link.buffered.clone(),
            gate: link.gate.clone(),
            progress: link.progress.clone(),
            shared: link.stream.clone(),
            egress: egress.clone(),
        };
        let (host, remote) = (host.to_owned(), remote.clone());
        let refused = remote.clone();
        if !egress.spawn(move || serve(&host, port, id, remote, parts)) {
            link.progress.close(&refused, id, Some(TOO_MANY_THREADS.to_owned()));
        }
        link
    }

    pub fn write(&self, bytes: &[u8]) {
        self.buffered.fetch_add(bytes.len(), Ordering::SeqCst);
        let _ = self.commands.send(Command::Write(bytes.to_vec()));
    }

    pub fn end(&self) {
        let _ = self.commands.send(Command::End);
    }

    pub fn pause(&self) {
        self.gate.set(true);
    }

    pub fn consumed(&self, bytes: usize) {
        self.gate.consumed(bytes);
    }

    pub fn resume(&self) {
        self.gate.set(false);
    }

    #[must_use]
    pub fn buffered(&self) -> usize {
        self.buffered.load(Ordering::SeqCst)
    }

    pub fn destroy(&self) {
        self.progress.cancelled.store(true, Ordering::SeqCst);
        self.gate.set(false);
        if let Some(stream) = self.stream.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
            let _ = stream.shutdown(Shutdown::Both);
        }
        let _ = self.commands.send(Command::End);
    }
}

#[derive(Debug)]
pub struct UdpLink {
    socket: Option<UdpSocket>,
    cancelled: Arc<AtomicBool>,
}

fn udp_cause(error: &std::io::Error) -> CloseCause {
    if error.kind() == ErrorKind::ConnectionRefused {
        CloseCause::Refused
    } else {
        CloseCause::Failed(error.to_string())
    }
}

fn udp_open(egress: &Egress, host: &str, port: u16) -> std::io::Result<UdpSocket> {
    let socket = UdpSocket::bind((IpAddr::from([0, 0, 0, 0]), 0))?;
    socket.connect(egress.resolve(host, port)?)?;
    socket.set_read_timeout(Some(UDP_POLL))?;
    Ok(socket)
}

fn udp_read(socket: &UdpSocket, id: FlowId, remote: &Remote, cancelled: &AtomicBool) {
    let mut datagram = vec![0; UDP_DATAGRAM_BYTES];
    while !cancelled.load(Ordering::SeqCst) {
        match socket.recv(&mut datagram) {
            Ok(count) => {
                if !post(remote, NetEvent::UdpMessage(id, datagram[..count].to_vec())) {
                    return;
                }
            }
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                ) => {}
            Err(error) => {
                if !cancelled.swap(true, Ordering::SeqCst) {
                    post(remote, NetEvent::UdpClosed(id, udp_cause(&error)));
                }
                return;
            }
        }
    }
}

impl UdpLink {
    pub fn open(id: FlowId, host: &str, port: u16, remote: &Remote, egress: &Egress) -> Self {
        let cancelled = Arc::new(AtomicBool::new(false));
        let refused = remote.clone();
        match udp_open(egress, host, port) {
            Ok(socket) => {
                let (remote, flag) = (remote.clone(), cancelled.clone());
                let reader = socket.try_clone();
                let started =
                    reader.is_ok_and(|reader| egress.spawn(move || udp_read(&reader, id, &remote, &flag)));
                if !started {
                    cancelled.store(true, Ordering::SeqCst);
                    post(&refused, NetEvent::UdpClosed(id, CloseCause::Failed(TOO_MANY_THREADS.to_owned())));
                }
                Self { socket: Some(socket), cancelled }
            }
            Err(error) => {
                cancelled.store(true, Ordering::SeqCst);
                post(remote, NetEvent::UdpClosed(id, udp_cause(&error)));
                Self { socket: None, cancelled }
            }
        }
    }

    pub fn send(&self, bytes: &[u8]) {
        if let Some(socket) = &self.socket {
            let _ = socket.send(bytes);
        }
    }

    pub fn close(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }
}

impl Drop for UdpLink {
    fn drop(&mut self) {
        self.close();
    }
}

fn dotted_to_number(address: std::net::Ipv4Addr) -> u32 {
    u32::from(address)
}

fn lookup_failure(error: &std::io::Error) -> LookupResult {
    let text = error.to_string();
    if NOT_FOUND_MARKERS.iter().any(|marker| text.contains(marker)) || error.kind() == ErrorKind::NotFound {
        LookupResult::NotFound
    } else {
        LookupResult::ServerFailure(text)
    }
}

pub fn lookup(token: Token, name: &str, remote: &Remote, egress: &Egress) {
    let (name, remote) = (name.to_owned(), remote.clone());
    let refused = remote.clone();
    let started = egress.spawn(move || {
        let result = match (name.as_str(), 0).to_socket_addrs() {
            Ok(addresses) => {
                let mut found: Vec<u32> = addresses
                    .filter_map(|address| match address {
                        SocketAddr::V4(v4) => Some(dotted_to_number(*v4.ip())),
                        SocketAddr::V6(_) => None,
                    })
                    .collect();
                found.dedup();
                if found.is_empty() { LookupResult::NotFound } else { LookupResult::Addresses(found) }
            }
            Err(error) => lookup_failure(&error),
        };
        post(&remote, NetEvent::LookupDone(token, result));
    });
    if !started {
        let busy = LookupResult::ServerFailure(TOO_MANY_LOOKUPS.to_owned());
        post(&refused, NetEvent::LookupDone(token, busy));
    }
}

#[cfg(test)]
mod tests {
    use std::net::{TcpListener, UdpSocket};
    use std::thread;

    use std::time::Instant;

    use super::super::egress::MAX_SOCKET_THREADS;
    use super::*;
    use crate::events::event_channel;
    use crate::interrupts::Interrupts;

    const WAIT: Duration = Duration::from_secs(10);
    const POLL: Duration = Duration::from_millis(10);
    const LOCALHOST: &str = "127.0.0.1";
    const CONN: ConnId = 3;
    const FLOW: FlowId = 9;
    const TOKEN: Token = 5;

    fn next(events: &Receiver<HostEvent>) -> NetEvent {
        match events.recv_timeout(WAIT).unwrap() {
            HostEvent::Net(event) => event,
            other => panic!("unexpected event {other:?}"),
        }
    }

    fn finish(handle: thread::JoinHandle<()>) {
        let deadline = Instant::now() + WAIT;
        while !handle.is_finished() {
            assert!(Instant::now() < deadline, "a helper thread did not finish in time");
            thread::sleep(POLL);
        }
        handle.join().unwrap();
    }

    fn local_egress() -> Egress {
        Egress::new(egress_policy::Policy::loopback_allowed(), MAX_SOCKET_THREADS)
    }

    fn channel_pair() -> (Remote, Receiver<HostEvent>) {
        event_channel(Arc::new(Interrupts::default()))
    }

    #[test]
    fn a_tcp_link_connects_sends_receives_drains_and_closes_after_both_ends_finish() {
        let listener = TcpListener::bind((LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let echo = thread::spawn(move || {
            let (mut peer, _) = listener.accept().unwrap();
            let mut received = Vec::new();
            peer.read_to_end(&mut received).unwrap();
            peer.write_all(&received).unwrap();
        });
        let (remote, events) = channel_pair();
        let link = TcpLink::connect(CONN, LOCALHOST, port, &remote, &local_egress());
        assert!(matches!(next(&events), NetEvent::TcpConnected(CONN)));
        link.write(b"ping");
        assert_eq!(link.buffered(), 4);
        link.end();
        let mut echoed = Vec::new();
        let (mut drained, mut remote_end, mut closed) = (false, false, false);
        while !closed {
            match next(&events) {
                NetEvent::TcpData(CONN, bytes) => echoed.extend(bytes),
                NetEvent::TcpDrained(CONN) => drained = true,
                NetEvent::TcpRemoteEnd(CONN) => remote_end = true,
                NetEvent::TcpClosed(CONN, None) => closed = true,
                other => panic!("unexpected {other:?}"),
            }
        }
        assert_eq!((echoed.as_slice(), drained, remote_end), (b"ping".as_slice(), true, true));
        assert_eq!(link.buffered(), 0);
        finish(echo);
    }

    #[test]
    fn connecting_to_a_closed_port_reports_a_close_with_the_error() {
        let port = TcpListener::bind((LOCALHOST, 0)).unwrap().local_addr().unwrap().port();
        let (remote, events) = channel_pair();
        let _link = TcpLink::connect(CONN, LOCALHOST, port, &remote, &local_egress());
        assert!(matches!(next(&events), NetEvent::TcpClosed(CONN, Some(_))));
    }

    #[test]
    fn a_paused_link_holds_back_data_until_it_is_resumed() {
        let listener = TcpListener::bind((LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let sender = thread::spawn(move || {
            let (mut peer, _) = listener.accept().unwrap();
            peer.write_all(b"late").unwrap();
        });
        let (remote, events) = channel_pair();
        let link = TcpLink::connect(CONN, LOCALHOST, port, &remote, &local_egress());
        link.pause();
        assert!(matches!(next(&events), NetEvent::TcpConnected(CONN)));
        finish(sender);
        assert!(events.recv_timeout(UDP_POLL).is_err());
        link.resume();
        assert!(matches!(next(&events), NetEvent::TcpData(CONN, bytes) if bytes == b"late"));
        link.destroy();
    }

    #[test]
    fn a_reader_stops_posting_data_the_machine_has_not_consumed() {
        const SENT_BYTES: usize = 4 * 1024 * 1024;
        let listener = TcpListener::bind((LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let sender = thread::spawn(move || {
            let (mut peer, _) = listener.accept().unwrap();
            peer.set_write_timeout(Some(WAIT)).unwrap();
            let _ = peer.write_all(&vec![7_u8; SENT_BYTES]);
        });
        let (remote, events) = channel_pair();
        let link = TcpLink::connect(CONN, LOCALHOST, port, &remote, &local_egress());
        assert!(matches!(next(&events), NetEvent::TcpConnected(CONN)));
        thread::sleep(UDP_POLL * 2);
        let mut posted = 0;
        while let Ok(HostEvent::Net(NetEvent::TcpData(_, bytes))) = events.try_recv() {
            posted += bytes.len();
        }
        assert!(posted <= IN_FLIGHT_LIMIT_BYTES + READ_CHUNK_BYTES, "{posted}");
        link.consumed(posted);
        assert!(matches!(next(&events), NetEvent::TcpData(CONN, _)));
        link.destroy();
        drop(link);
        finish(sender);
    }

    #[test]
    fn a_connection_to_a_private_address_is_refused_by_the_egress_policy_before_any_socket_opens() {
        let (remote, events) = channel_pair();
        let strict = Egress::new(egress_policy::Policy::strict(), MAX_SOCKET_THREADS);
        let _link = TcpLink::connect(CONN, LOCALHOST, 80, &remote, &strict);
        assert!(
            matches!(next(&events), NetEvent::TcpClosed(CONN, Some(reason)) if reason.contains("blocked"))
        );
    }

    #[test]
    fn a_connection_beyond_the_thread_budget_is_closed_with_a_reason() {
        let (remote, events) = channel_pair();
        let none = Egress::new(egress_policy::Policy::loopback_allowed(), 0);
        let _link = TcpLink::connect(CONN, LOCALHOST, 80, &remote, &none);
        assert!(
            matches!(next(&events), NetEvent::TcpClosed(CONN, Some(reason)) if reason.contains("too many"))
        );
        lookup(TOKEN, LOCALHOST, &remote, &none);
        assert!(matches!(next(&events), NetEvent::LookupDone(TOKEN, LookupResult::ServerFailure(_))));
    }

    #[test]
    fn dropping_a_udp_link_stops_its_reader_and_frees_its_thread_slot() {
        let peer = UdpSocket::bind((LOCALHOST, 0)).unwrap();
        let port = peer.local_addr().unwrap().port();
        let (remote, _events) = channel_pair();
        let single = Egress::new(egress_policy::Policy::loopback_allowed(), 1);
        let link = UdpLink::open(FLOW, LOCALHOST, port, &remote, &single);
        drop(link);
        let deadline = Instant::now() + WAIT;
        while !single.spawn(|| {}) {
            assert!(Instant::now() < deadline, "the reader of the dropped link kept its slot");
            thread::sleep(POLL);
        }
    }

    #[test]
    fn a_udp_link_exchanges_datagrams_with_a_peer() {
        let peer = UdpSocket::bind((LOCALHOST, 0)).unwrap();
        let port = peer.local_addr().unwrap().port();
        let (remote, events) = channel_pair();
        let link = UdpLink::open(FLOW, LOCALHOST, port, &remote, &local_egress());
        link.send(b"query");
        let mut buffer = [0_u8; 16];
        let (count, from) = peer.recv_from(&mut buffer).unwrap();
        assert_eq!(&buffer[..count], b"query");
        peer.send_to(b"answer", from).unwrap();
        assert!(matches!(next(&events), NetEvent::UdpMessage(FLOW, bytes) if bytes == b"answer"));
        link.close();
    }

    #[test]
    fn lookups_resolve_an_ipv4_literal_and_report_an_unknown_name_as_not_found() {
        let (remote, events) = channel_pair();
        lookup(TOKEN, LOCALHOST, &remote, &local_egress());
        assert!(
            matches!(next(&events), NetEvent::LookupDone(TOKEN, LookupResult::Addresses(found)) if found == [0x7f00_0001])
        );
        lookup(TOKEN, "nonexistent.invalid", &remote, &local_egress());
        assert!(matches!(
            next(&events),
            NetEvent::LookupDone(TOKEN, LookupResult::NotFound | LookupResult::ServerFailure(_))
        ));
    }
}
