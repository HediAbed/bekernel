use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use crate::core::Core;
use crate::env::Env;
use crate::flow::Flow;
use crate::frames::{TcpOut, TcpSegment};
use crate::ids::{ConnId, next_unused};
use crate::proto::{
    ACK, FIN, RST, SYN, TCP_ACK, TCP_DPORT, TCP_FLAGS, TCP_HEADER, TCP_OFFSET, TCP_OFFSET_SHIFT,
    TCP_OFFSET_UNIT, TCP_OPTIONS_FROM, TCP_SEQ, TCP_SPORT, TCP_WINDOW,
};
use crate::seq;
use crate::tcp::{Segment, TcpConn, initial_sequence};
use crate::wire::{Fault, be16, be32, byte, sub};

pub type TcpKey = (u16, u32, u16);

pub const MAX_CONNECTIONS: usize = 1024;
const OPTION_END: u8 = 0;
const OPTION_NOP: u8 = 1;
const OPTION_MSS: u8 = 2;
const OPTION_WINDOW_SCALE: u8 = 3;
const MIN_OPTION_LENGTH: u8 = 2;
const MSS_VALUE_AT: usize = 2;
const SCALE_VALUE_AT: usize = 2;
const MAX_SCALE: u8 = 14;
const LENGTH_AT: usize = 1;

struct Arrival<'a> {
    frame: &'a [u8],
    options: (usize, usize),
    payload: &'a [u8],
}

#[derive(Debug)]
struct Entry {
    key: TcpKey,
    conn: Rc<TcpConn>,
}

#[derive(Debug, Default)]
struct Slots {
    entries: BTreeMap<ConnId, Entry>,
    keys: HashMap<TcpKey, ConnId>,
}

#[derive(Debug, Default)]
pub struct TcpTable {
    slots: RefCell<Slots>,
    last_id: Cell<ConnId>,
}

fn parse_options(frame: &[u8], span: (usize, usize), segment: &mut Segment) -> Result<(), Fault> {
    let (from, to) = span;
    let mut at = from;
    while at < to {
        match frame.get(at).copied() {
            Some(OPTION_END) => break,
            Some(OPTION_NOP) => {
                at += 1;
                continue;
            }
            Some(OPTION_MSS) => segment.mss = Some(be16(frame, at + MSS_VALUE_AT)?),
            Some(OPTION_WINDOW_SCALE) => {
                let scale = frame.get(at + SCALE_VALUE_AT).copied().unwrap_or_default();
                segment.window_scale = Some(scale.min(MAX_SCALE));
            }
            _ => {}
        }
        let Some(length) = frame.get(at + LENGTH_AT) else {
            break;
        };
        at += usize::from((*length).max(MIN_OPTION_LENGTH));
    }
    Ok(())
}

fn parse_segment(frame: &[u8], l4: usize) -> Result<Segment, Fault> {
    Ok(Segment {
        source_port: be16(frame, l4 + TCP_SPORT)?,
        destination_port: be16(frame, l4 + TCP_DPORT)?,
        seq: be32(frame, l4 + TCP_SEQ)?,
        ack: be32(frame, l4 + TCP_ACK)?,
        flags: byte(frame, l4 + TCP_FLAGS)?,
        window: be16(frame, l4 + TCP_WINDOW)?,
        mss: None,
        window_scale: None,
    })
}

impl TcpTable {
    fn live(&self) -> Vec<(TcpKey, Rc<TcpConn>)> {
        let slots = self.slots.borrow();
        let open = slots.entries.values().filter(|entry| !entry.conn.is_closed());
        open.map(|entry| (entry.key, Rc::clone(&entry.conn))).collect()
    }

    pub fn len(&self) -> usize {
        self.slots.borrow().entries.values().filter(|entry| !entry.conn.is_closed()).count()
    }

    pub fn keys(&self) -> Vec<TcpKey> {
        self.live().into_iter().map(|(key, _)| key).collect()
    }

    pub fn get(&self, id: ConnId) -> Option<Rc<TcpConn>> {
        let slots = self.slots.borrow();
        slots.entries.get(&id).filter(|entry| !entry.conn.is_closed()).map(|entry| Rc::clone(&entry.conn))
    }

    pub fn id_of(&self, key: TcpKey) -> Option<ConnId> {
        let id = self.slots.borrow().keys.get(&key).copied()?;
        self.get(id).map(|_| id)
    }

    pub fn dispatch(&self, id: ConnId, action: impl FnOnce(&TcpConn) -> Flow) -> Flow {
        let Some(conn) = self.get(id) else {
            return Ok(());
        };
        let outcome = action(&conn);
        self.reap(id);
        outcome
    }

    fn reap(&self, id: ConnId) {
        let mut slots = self.slots.borrow_mut();
        let Some(entry) = slots.entries.get(&id).filter(|entry| entry.conn.is_closed()) else {
            return;
        };
        let key = entry.key;
        slots.entries.remove(&id);
        if slots.keys.get(&key) == Some(&id) {
            slots.keys.remove(&key);
        }
    }

    pub fn close_key(&self, core: &Core, env: &mut impl Env, key: TcpKey) -> Flow {
        match self.id_of(key) {
            Some(id) => self.dispatch(id, |conn| conn.close(core, env)),
            None => Ok(()),
        }
    }

    pub fn close_all(&self, core: &Core, env: &mut impl Env) -> Flow {
        for (_, conn) in self.live() {
            let outcome = conn.close(core, env);
            self.reap(conn.id());
            outcome?;
        }
        Ok(())
    }

    fn register(&self, key: TcpKey, segment: &Segment, iss: u32) -> ConnId {
        let mut slots = self.slots.borrow_mut();
        let id = next_unused(&self.last_id, |candidate| slots.entries.contains_key(&candidate));
        let conn = Rc::new(TcpConn::new(id, segment, key.1, iss));
        slots.entries.insert(id, Entry { key, conn });
        slots.keys.insert(key, id);
        id
    }

    fn open(&self, core: &Core, env: &mut impl Env, key: TcpKey, segment: &Segment) -> Flow {
        let iss = initial_sequence(env.random()?);
        if self.len() >= MAX_CONNECTIONS {
            return TcpConn::new(0, segment, key.1, iss).refuse(core, env, None);
        }
        let id = self.register(key, segment, iss);
        core.stats.tcp_opened.bump();
        self.dispatch(id, |conn| conn.connect(core, env))
    }

    pub fn receive(
        &self,
        core: &Core,
        env: &mut impl Env,
        frame: &[u8],
        packet: (u32, usize, usize),
    ) -> Flow {
        let (destination, l4, end) = packet;
        if end.saturating_sub(l4) < TCP_HEADER {
            return Ok(());
        }
        let header = usize::from(byte(frame, l4 + TCP_OFFSET)? >> TCP_OFFSET_SHIFT) * TCP_OFFSET_UNIT;
        let mut segment = parse_segment(frame, l4)?;
        let payload = sub(frame, l4 + header, end);
        let key = (segment.source_port, destination, segment.destination_port);
        let existing = self.id_of(key);
        if segment.flags & (SYN | ACK) == SYN {
            let arrival = Arrival { frame, options: (l4 + TCP_OPTIONS_FROM, l4 + header), payload };
            return self.receive_syn(core, env, (key, existing), &mut segment, &arrival);
        }
        if let Some(id) = existing {
            return self.dispatch(id, |conn| conn.input(core, env, &segment, payload));
        }
        if segment.flags & RST == 0 {
            return Self::reset(core, env, destination, &segment, payload);
        }
        Ok(())
    }

    fn receive_syn(
        &self,
        core: &Core,
        env: &mut impl Env,
        known: (TcpKey, Option<ConnId>),
        segment: &mut Segment,
        arrival: &Arrival<'_>,
    ) -> Flow {
        let (key, existing) = known;
        let payload = arrival.payload;
        if let Some(id) = existing {
            let retransmitted = self.get(id).is_some_and(|conn| conn.irs() == segment.seq);
            if retransmitted {
                let copy = *segment;
                return self.dispatch(id, |conn| conn.input(core, env, &copy, payload));
            }
            self.close_key(core, env, key)?;
        }
        parse_options(arrival.frame, arrival.options, segment)?;
        self.open(core, env, key, segment)
    }

    fn reset(core: &Core, env: &mut impl Env, destination: u32, segment: &Segment, payload: &[u8]) -> Flow {
        let mut out = TcpOut {
            remote: destination,
            remote_port: segment.destination_port,
            guest_port: segment.source_port,
            rcv_nxt: 0,
            snd_una: 0,
        };
        let reply = if segment.flags & ACK == 0 {
            let fin = u32::from(segment.flags & FIN != 0);
            let covered = u32::try_from(payload.len()).unwrap_or_default().wrapping_add(fin);
            out.rcv_nxt = seq::add(segment.seq, covered);
            TcpSegment { flags: RST | ACK, seq: 0, payload_len: 0, options: &[], window: 0 }
        } else {
            TcpSegment { flags: RST, seq: segment.ack, payload_len: 0, options: &[], window: 0 }
        };
        core.send_tcp(env, &out, &reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: TcpKey = (1000, 0x0a00_0001, 80);
    const OTHER_KEY: TcpKey = (1001, 0x0a00_0001, 80);

    #[test]
    fn a_wrapped_connection_id_never_replaces_a_live_connection() {
        let table = TcpTable::default();
        let live = table.register(KEY, &Segment::default(), 1);
        table.last_id.set(live.wrapping_sub(1));
        let next = table.register(OTHER_KEY, &Segment::default(), 2);
        assert_ne!(live, next);
        assert_eq!(table.id_of(KEY), Some(live));
        assert_eq!(table.id_of(OTHER_KEY), Some(next));
        assert_eq!(table.len(), 2);
    }
}
