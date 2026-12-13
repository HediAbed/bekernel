use std::cell::{Cell, RefCell};

use crate::addr::{backend_host, dotted};
use crate::core::{Core, TimerOwner};
use crate::env::Env;
use crate::flow::Flow;
use crate::frames::{TcpOut, TcpSegment};
use crate::ids::{ConnId, TimerId};
use crate::logs::PREFIX;
use crate::proto::{ACK, FIN, IP_HEADER, PSH, RST, SYN, TCP_HEADER};
use crate::queue::ByteQueue;
use crate::seq;
use crate::wire::{low16, low32, truncated};

pub const RECEIVE_BUFFER: u32 = 256 * 1024;
pub const SEND_BUFFER_HIGH: usize = 512 * 1024;
const SEND_LIMIT_FACTOR: usize = 2;
pub const SEND_QUEUE_LIMIT: usize = SEND_BUFFER_HIGH * SEND_LIMIT_FACTOR;
const MAX_IPV4_LENGTH: usize = 0xffff;
pub const MAX_SEGMENT_PAYLOAD: usize = MAX_IPV4_LENGTH - IP_HEADER - TCP_HEADER;
const RTO_MS: u32 = 1000;
const RTO_MAX_MS: u32 = 8000;
const MAX_RETRIES: u32 = 8;
const DEFAULT_MSS: u32 = 536;
const MAX_WINDOW: u32 = 0xffff;
const RECEIVE_SCALE: u32 = 4;
const ADVERTISED_MSS: [u8; 4] = [2, 4, 0x05, 0xb4];
const SCALE_OPTION_PREFIX: [u8; 3] = [1, 3, 3];
const HALF: usize = 2;
const BACKOFF: u32 = 2;
const RANDOM_SPAN: f64 = 4_294_967_296.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Connecting,
    SynRcvd,
    Established,
    Closed,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Segment {
    pub source_port: u16,
    pub destination_port: u16,
    pub seq: u32,
    pub ack: u32,
    pub flags: u8,
    pub window: u16,
    pub mss: Option<u16>,
    pub window_scale: Option<u8>,
}

#[derive(Debug, Clone, Copy, Default)]
struct Closing {
    remote_eof: bool,
    fin_sent: bool,
    guest_fin: bool,
}

#[derive(Debug, Clone, Copy)]
struct Tcb {
    rcv_nxt: u32,
    snd_una: u32,
    snd_nxt: u32,
    window_edge: u32,
    state: State,
    closing: Closing,
    paused: bool,
    rto: u32,
    retries: u32,
    timer: Option<TimerId>,
    last_window: u32,
    connected: bool,
}

#[derive(Debug)]
pub struct TcpConn {
    id: ConnId,
    guest_port: u16,
    remote: u32,
    port: u16,
    irs: u32,
    iss: u32,
    mss: u32,
    send_scale: u32,
    receive_scale: u32,
    tcb: Cell<Tcb>,
    sendq: RefCell<ByteQueue>,
}

pub fn initial_sequence(random: f64) -> u32 {
    low32(truncated(random * RANDOM_SPAN))
}

impl TcpConn {
    pub fn new(id: ConnId, segment: &Segment, remote: u32, iss: u32) -> Self {
        let send_scale = segment.window_scale.map_or(0, u32::from);
        let tcb = Tcb {
            rcv_nxt: seq::add(segment.seq, 1),
            snd_una: iss,
            snd_nxt: iss,
            window_edge: seq::add(seq::add(iss, 1), u32::from(segment.window)),
            state: State::Connecting,
            closing: Closing::default(),
            paused: false,
            rto: RTO_MS,
            retries: 0,
            timer: None,
            last_window: 0,
            connected: false,
        };
        Self {
            id,
            guest_port: segment.source_port,
            remote,
            port: segment.destination_port,
            irs: segment.seq,
            iss,
            mss: segment
                .mss
                .map_or(DEFAULT_MSS, u32::from)
                .min(u32::try_from(MAX_SEGMENT_PAYLOAD).unwrap_or(u32::MAX)),
            send_scale,
            receive_scale: if segment.window_scale.is_some() { RECEIVE_SCALE } else { 0 },
            tcb: Cell::new(tcb),
            sendq: RefCell::new(ByteQueue::default()),
        }
    }

    pub const fn id(&self) -> ConnId {
        self.id
    }

    pub const fn irs(&self) -> u32 {
        self.irs
    }

    pub fn is_closed(&self) -> bool {
        self.tcb().state == State::Closed
    }

    fn tcb(&self) -> Tcb {
        self.tcb.get()
    }

    fn update(&self, change: impl FnOnce(&mut Tcb)) {
        let mut tcb = self.tcb.get();
        change(&mut tcb);
        self.tcb.set(tcb);
    }

    fn queued(&self) -> usize {
        self.sendq.borrow().len()
    }

    fn out(&self) -> TcpOut {
        let tcb = self.tcb();
        TcpOut {
            remote: self.remote,
            remote_port: self.port,
            guest_port: self.guest_port,
            rcv_nxt: tcb.rcv_nxt,
            snd_una: tcb.snd_una,
        }
    }

    fn label(&self) -> String {
        format!("{}:{}", dotted(self.remote), self.port)
    }

    fn receive_window(&self, env: &mut impl Env) -> Flow<u32> {
        let buffered = if self.tcb().connected { env.tcp_buffered(self.id)? } else { 0 };
        let free = RECEIVE_BUFFER.saturating_sub(buffered);
        Ok((free >> self.receive_scale).min(MAX_WINDOW))
    }

    fn send(
        &self,
        core: &Core,
        env: &mut impl Env,
        flags: u8,
        seq: u32,
        payload_len: usize,
        options: &[u8],
    ) -> Flow {
        let window = self.receive_window(env)?;
        self.update(|tcb| tcb.last_window = window << self.receive_scale);
        let segment = TcpSegment { flags, seq, payload_len, options, window: low16(u64::from(window)) };
        let frame = core.tcp_frame(&self.out(), &segment, Some(&self.sendq.borrow()));
        core.emit(env, frame)
    }

    fn ack(&self, core: &Core, env: &mut impl Env) -> Flow {
        self.send(core, env, ACK, self.tcb().snd_nxt, 0, &[])
    }

    fn syn_ack(&self, core: &Core, env: &mut impl Env) -> Flow {
        let mut options = ADVERTISED_MSS.to_vec();
        if self.send_scale != 0 || self.receive_scale != 0 {
            options.extend(SCALE_OPTION_PREFIX);
            options.push(u8::try_from(self.receive_scale).unwrap_or_default());
        }
        self.send(core, env, SYN | ACK, self.iss, 0, &options)?;
        self.update(|tcb| tcb.snd_nxt = seq::add(self.iss, 1));
        self.arm_timer(core, env)
    }

    fn flush(&self, core: &Core, env: &mut impl Env) -> Flow {
        if self.tcb().state != State::Established {
            return Ok(());
        }
        let mut sent = false;
        while let Some(count) = self.next_segment_len() {
            self.send(core, env, ACK | PSH, self.tcb().snd_nxt, count, &[])?;
            self.update(|tcb| tcb.snd_nxt = seq::add(tcb.snd_nxt, u32::try_from(count).unwrap_or_default()));
            sent = true;
        }
        if self.fin_due() {
            self.send(core, env, FIN | ACK, self.tcb().snd_nxt, 0, &[])?;
            self.update(|tcb| {
                tcb.snd_nxt = seq::add(tcb.snd_nxt, 1);
                tcb.closing.fin_sent = true;
            });
            sent = true;
        }
        let tcb = self.tcb();
        if sent || (self.queued() > 0 && seq::diff(tcb.window_edge, tcb.snd_nxt) <= 0) {
            self.arm_timer(core, env)?;
        }
        self.resume_if_drained(env)
    }

    fn fin_due(&self) -> bool {
        let tcb = self.tcb();
        let in_flight = i64::from(seq::diff(tcb.snd_nxt, tcb.snd_una));
        let queued = i64::try_from(self.queued()).unwrap_or(i64::MAX);
        tcb.closing.remote_eof && !tcb.closing.fin_sent && in_flight == queued
    }

    fn resume_if_drained(&self, env: &mut impl Env) -> Flow {
        let tcb = self.tcb();
        if !(tcb.paused && self.queued() < SEND_BUFFER_HIGH / HALF) {
            return Ok(());
        }
        self.update(|tcb| tcb.paused = false);
        if tcb.connected { env.tcp_resume(self.id) } else { Ok(()) }
    }

    fn next_segment_len(&self) -> Option<usize> {
        let tcb = self.tcb();
        let offset = i64::from(seq::diff(tcb.snd_nxt, tcb.snd_una));
        let unsent = i64::try_from(self.queued()).unwrap_or(i64::MAX) - offset;
        let room = i64::from(seq::diff(tcb.window_edge, tcb.snd_nxt));
        let count = unsent.min(room).min(i64::from(self.mss));
        usize::try_from(count).ok().filter(|count| *count > 0)
    }

    fn arm_timer(&self, core: &Core, env: &mut impl Env) -> Flow {
        if self.tcb().timer.is_none() {
            let timer = core.arm(env, TimerOwner::Tcp(self.id), self.tcb().rto)?;
            self.update(|tcb| tcb.timer = Some(timer));
        }
        Ok(())
    }

    fn clear_timer(&self, core: &Core, env: &mut impl Env) -> Flow {
        let Some(timer) = self.tcb().timer else {
            return Ok(());
        };
        self.update(|tcb| tcb.timer = None);
        core.disarm(env, timer)
    }

    pub fn on_timer(&self, core: &Core, env: &mut impl Env) -> Flow {
        self.update(|tcb| tcb.timer = None);
        if self.is_closed() {
            return Ok(());
        }
        self.update(|tcb| tcb.retries += 1);
        if self.tcb().retries > MAX_RETRIES {
            env.log(&format!("{PREFIX} tcp {}: guest unresponsive, resetting", self.label()))?;
            self.send(core, env, RST | ACK, self.tcb().snd_nxt, 0, &[])?;
            return self.close(core, env);
        }
        self.update(|tcb| tcb.rto = tcb.rto.saturating_mul(BACKOFF).min(RTO_MAX_MS));
        let tcb = self.tcb();
        if tcb.state == State::SynRcvd {
            self.update(|tcb| tcb.snd_nxt = self.iss);
            self.syn_ack(core, env)
        } else if seq::diff(tcb.snd_nxt, tcb.snd_una) > 0 {
            self.update(|tcb| {
                tcb.snd_nxt = tcb.snd_una;
                tcb.closing.fin_sent = false;
            });
            self.flush(core, env)
        } else if self.queued() > 0 {
            self.send(core, env, ACK, seq::add(tcb.snd_una, u32::MAX), 0, &[])?;
            self.arm_timer(core, env)
        } else {
            Ok(())
        }
    }

    pub fn connect(&self, core: &Core, env: &mut impl Env) -> Flow {
        let Some(host) = backend_host(self.remote, core.config.host_loopback, core.config.has_tunnel) else {
            return self.refuse(core, env, None);
        };
        env.tcp_connect(self.id, &host, self.port)?;
        self.update(|tcb| tcb.connected = true);
        Ok(())
    }

    pub fn refuse(&self, core: &Core, env: &mut impl Env, error: Option<&str>) -> Flow {
        if let Some(message) = error {
            env.log(&format!("{PREFIX} tcp connect {}: {message}", self.label()))?;
        }
        let segment = TcpSegment { flags: RST | ACK, seq: 0, payload_len: 0, options: &[], window: 0 };
        core.send_tcp(env, &self.out(), &segment)?;
        self.close(core, env)
    }

    pub fn close(&self, core: &Core, env: &mut impl Env) -> Flow {
        if self.is_closed() {
            return Ok(());
        }
        self.update(|tcb| tcb.state = State::Closed);
        self.clear_timer(core, env)?;
        if self.tcb().connected { env.tcp_destroy(self.id) } else { Ok(()) }
    }

    fn maybe_done(&self, core: &Core, env: &mut impl Env) -> Flow {
        let tcb = self.tcb();
        if tcb.closing.guest_fin && tcb.closing.fin_sent && tcb.snd_una == tcb.snd_nxt {
            self.close(core, env)
        } else {
            Ok(())
        }
    }

    pub fn on_connected(&self, core: &Core, env: &mut impl Env) -> Flow {
        if self.tcb().state != State::Connecting {
            return Ok(());
        }
        self.update(|tcb| tcb.state = State::SynRcvd);
        self.syn_ack(core, env)
    }

    pub fn on_data(&self, core: &Core, env: &mut impl Env, data: &[u8]) -> Flow {
        if self.is_closed() {
            return Ok(());
        }
        if self.sendq.borrow_mut().push(data, SEND_QUEUE_LIMIT).is_err() {
            return self.on_overflow(core, env);
        }
        if !self.tcb().paused && self.queued() >= SEND_BUFFER_HIGH {
            self.update(|tcb| tcb.paused = true);
            env.tcp_pause(self.id)?;
        }
        self.flush(core, env)
    }

    pub fn on_overflow(&self, core: &Core, env: &mut impl Env) -> Flow {
        if self.is_closed() {
            return Ok(());
        }
        env.log(&format!("{PREFIX} tcp {}: send queue overflow, resetting", self.label()))?;
        self.send(core, env, RST | ACK, self.tcb().snd_nxt, 0, &[])?;
        self.close(core, env)
    }

    pub fn on_remote_end(&self, core: &Core, env: &mut impl Env) -> Flow {
        if self.is_closed() {
            return Ok(());
        }
        self.update(|tcb| tcb.closing.remote_eof = true);
        self.flush(core, env)
    }

    pub fn on_drained(&self, core: &Core, env: &mut impl Env) -> Flow {
        let tcb = self.tcb();
        if tcb.state == State::Established && tcb.last_window < RECEIVE_BUFFER / BACKOFF {
            self.ack(core, env)
        } else {
            Ok(())
        }
    }

    pub fn on_closed(&self, core: &Core, env: &mut impl Env, error: Option<&str>) -> Flow {
        match (self.tcb().state, error) {
            (State::Closed, _) => Ok(()),
            (State::Connecting, error) => self.refuse(core, env, error),
            (_, Some(message)) => {
                env.log(&format!("{PREFIX} tcp {}: {message}", self.label()))?;
                self.send(core, env, RST | ACK, self.tcb().snd_nxt, 0, &[])?;
                self.close(core, env)
            }
            (_, None) => {
                self.update(|tcb| tcb.closing.remote_eof = true);
                self.flush(core, env)
            }
        }
    }

    fn acknowledge(&self, core: &Core, env: &mut impl Env, ack: u32) -> Flow {
        let tcb = self.tcb();
        let mut acknowledged = i64::from(seq::diff(ack, tcb.snd_una));
        if tcb.state == State::SynRcvd {
            self.update(|tcb| tcb.state = State::Established);
            acknowledged -= 1;
        }
        if tcb.closing.fin_sent && ack == tcb.snd_nxt {
            acknowledged -= 1;
        }
        self.sendq.borrow_mut().drop_front(usize::try_from(acknowledged).unwrap_or_default());
        self.update(|tcb| {
            tcb.snd_una = ack;
            tcb.retries = 0;
            tcb.rto = RTO_MS;
        });
        self.clear_timer(core, env)?;
        let tcb = self.tcb();
        if tcb.snd_una == tcb.snd_nxt { Ok(()) } else { self.arm_timer(core, env) }
    }

    pub fn input(&self, core: &Core, env: &mut impl Env, segment: &Segment, payload: &[u8]) -> Flow {
        if segment.flags & RST != 0 {
            return self.close(core, env);
        }
        if segment.flags & SYN != 0 {
            return self.repeated_syn(core, env);
        }
        if segment.flags & ACK == 0 || self.tcb().state == State::Connecting {
            return Ok(());
        }
        let ack = segment.ack;
        let tcb = self.tcb();
        if seq::lt(tcb.snd_una, ack) && seq::le(ack, tcb.snd_nxt) {
            self.acknowledge(core, env, ack)?;
        }
        if self.tcb().state == State::SynRcvd {
            return Ok(());
        }
        self.update(|tcb| {
            if seq::le(tcb.snd_una, ack) {
                tcb.window_edge = seq::add(ack, u32::from(segment.window) << self.send_scale);
            }
            if tcb.snd_una == tcb.snd_nxt {
                tcb.retries = 0;
            }
        });
        let Some(need_ack) = self.receive(core, env, segment, payload)? else {
            return Ok(());
        };
        let before = self.tcb().snd_nxt;
        self.flush(core, env)?;
        if need_ack && self.tcb().snd_nxt == before {
            self.ack(core, env)?;
        }
        self.maybe_done(core, env)
    }

    fn repeated_syn(&self, core: &Core, env: &mut impl Env) -> Flow {
        if self.tcb().state != State::SynRcvd {
            return Ok(());
        }
        self.update(|tcb| tcb.snd_nxt = self.iss);
        self.clear_timer(core, env)?;
        self.syn_ack(core, env)
    }

    fn receive(
        &self,
        core: &Core,
        env: &mut impl Env,
        segment: &Segment,
        payload: &[u8],
    ) -> Flow<Option<bool>> {
        let fin = segment.flags & FIN != 0;
        if payload.is_empty() && !fin {
            return Ok(Some(false));
        }
        let skip = seq::diff(self.tcb().rcv_nxt, segment.seq);
        let mut data = payload;
        if skip > 0 {
            let covered = usize::try_from(skip).unwrap_or(usize::MAX);
            if covered >= payload.len() + usize::from(fin) {
                self.ack(core, env)?;
                return Ok(None);
            }
            data = payload.get(covered.min(payload.len())..).unwrap_or_default();
        } else if skip < 0 {
            self.ack(core, env)?;
            return Ok(None);
        }
        if !data.is_empty() && !self.tcb().closing.guest_fin {
            env.tcp_write(self.id, data)?;
            let advance = u32::try_from(data.len()).unwrap_or_default();
            self.update(|tcb| tcb.rcv_nxt = seq::add(tcb.rcv_nxt, advance));
        }
        if fin && !self.tcb().closing.guest_fin {
            self.update(|tcb| {
                tcb.closing.guest_fin = true;
                tcb.rcv_nxt = seq::add(tcb.rcv_nxt, 1);
            });
            env.tcp_end(self.id)?;
        }
        Ok(Some(true))
    }
}
