use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use crate::core::{Core, TimerOwner};
use crate::env::{Env, Resolver, TunnelName};
use crate::flow::Flow;
use crate::ids::{TimerId, Token};
use crate::logs::PREFIX;
use crate::proto::{ETH_HEADER, FRAGMENT_MASK, UDP_DPORT, UDP_HEADER, UDP_LENGTH};
use crate::wire::{be16, be32, low16, put16, put32, sub, truncated, widen};

const HEADER: usize = 12;
const FLAGS_AT: usize = 2;
const QUESTIONS_AT: usize = 4;
const ANSWERS_AT: usize = 6;
const AUTHORITY_AT: usize = 8;
const ADDITIONAL_AT: usize = 10;
const RESPONSE_BIT: u8 = 0x80;
const RECURSION_DESIRED: u8 = 1;
const LABEL_POINTER_BITS: u8 = 0xc0;
const QUESTION_TAIL: usize = 5;
const TYPE_AT: usize = 1;
const CLASS_AT: usize = 3;
const TYPE_A: u16 = 1;
const TYPE_AAAA: u16 = 28;
const CLASS_IN: u16 = 1;
const RCODE_OK: u16 = 0;
const RCODE_SERVFAIL: u16 = 2;
const RCODE_NXDOMAIN: u16 = 3;
const RESPONSE_FLAGS: u16 = 0x8000;
const RECURSION_AVAILABLE: u16 = 0x80;
const RECURSION_SHIFT: u16 = 8;
const NAME_POINTER: u16 = 0xc00c;
const TTL_SECONDS: u32 = 60;
const ANSWER_RDATA_LENGTH: u16 = 4;
const ANSWER_LENGTH: usize = 16;
const ANSWER_TYPE: usize = 2;
const ANSWER_CLASS: usize = 4;
const ANSWER_TTL: usize = 6;
const ANSWER_RDLENGTH: usize = 10;
const ANSWER_ADDRESS: usize = 12;
const DNS_PORT: u16 = 53;
const BYTE_ORDER_MARK: [u8; 3] = [0xef, 0xbb, 0xbf];
pub const MAX_LOOKUPS: usize = 256;
pub const MAX_ANSWERS: usize = 256;
const FORWARD_MAX: usize = 256;
const FORWARD_PORT_BASE: u16 = 61000;
const FORWARD_PORT_SPAN: f64 = 4536.0;
const PORT_ATTEMPTS: u32 = 32;
pub const FORWARD_MS: u32 = 2000;
const IP_HEADER_WORDS_MASK: u8 = 15;
const IP_WORD_BYTES: usize = 4;
const IP_FRAGMENT_AT: usize = 6;
const IP_DESTINATION_AT: usize = 16;
const FIRST_FORWARD_INDEX: usize = 0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub name: String,
    pub kind: u16,
    pub class: u16,
    pub end: usize,
}

#[derive(Debug, Clone)]
pub struct Query {
    pub data: Vec<u8>,
    pub source: u32,
    pub source_port: u16,
    pub destination: u32,
    pub question: Question,
}

#[derive(Debug)]
pub struct Forward {
    id: u16,
    servers: Vec<Resolver>,
    next_index: Cell<usize>,
    timer: Cell<Option<TimerId>>,
    query: Query,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LookupResult {
    Addresses(Vec<u32>),
    NotFound,
    ServerFailure(String),
}

type Resumption = (Query, Option<Vec<u8>>);

#[derive(Debug, Default)]
pub struct Dns {
    lookups: RefCell<HashMap<Token, Query>>,
    resumed: RefCell<HashMap<Token, Resumption>>,
    forwards: RefCell<Vec<(u16, Rc<Forward>)>>,
}

fn decode_label(bytes: &[u8]) -> String {
    let text = bytes.strip_prefix(&BYTE_ORDER_MARK).unwrap_or(bytes);
    String::from_utf8_lossy(text).into_owned()
}

pub fn parse(data: &[u8]) -> Option<Question> {
    if data.len() < HEADER || data.get(FLAGS_AT)? & RESPONSE_BIT != 0 || be16(data, QUESTIONS_AT).ok()? != 1 {
        return None;
    }
    let mut labels = Vec::new();
    let mut at = HEADER;
    while at < data.len() && data.get(at) != Some(&0) {
        let length = usize::from(*data.get(at)?);
        if data.get(at)? & LABEL_POINTER_BITS != 0 {
            return None;
        }
        labels.push(decode_label(sub(data, at + 1, at + 1 + length)));
        at += 1 + length;
    }
    if at + QUESTION_TAIL > data.len() {
        return None;
    }
    let kind = be16(data, at + TYPE_AT).ok()?;
    let class = be16(data, at + CLASS_AT).ok()?;
    Some(Question { name: labels.join("."), kind, class, end: at + QUESTION_TAIL })
}

fn answer_record(address: u32) -> [u8; ANSWER_LENGTH] {
    let mut record = [0; ANSWER_LENGTH];
    put16(&mut record, 0, NAME_POINTER);
    put16(&mut record, ANSWER_TYPE, TYPE_A);
    put16(&mut record, ANSWER_CLASS, CLASS_IN);
    put32(&mut record, ANSWER_TTL, TTL_SECONDS);
    put16(&mut record, ANSWER_RDLENGTH, ANSWER_RDATA_LENGTH);
    put32(&mut record, ANSWER_ADDRESS, address);
    record
}

fn response(query: &Query, rcode: u16, addresses: &[u32]) -> Vec<u8> {
    let question_end = query.question.end;
    let mut reply = sub(&query.data, 0, question_end).to_vec();
    let recursion = u16::from(query.data.get(FLAGS_AT).copied().unwrap_or_default() & RECURSION_DESIRED);
    put16(&mut reply, FLAGS_AT, RESPONSE_FLAGS | recursion << RECURSION_SHIFT | RECURSION_AVAILABLE | rcode);
    let kept = &addresses[..addresses.len().min(MAX_ANSWERS)];
    put16(&mut reply, ANSWERS_AT, low16(widen(kept.len())));
    put16(&mut reply, AUTHORITY_AT, 0);
    put16(&mut reply, ADDITIONAL_AT, 0);
    for address in kept {
        reply.extend(answer_record(*address));
    }
    reply
}

impl Dns {
    fn forward_at(&self, port: u16) -> Option<usize> {
        self.forwards.borrow().iter().position(|(held, _)| *held == port)
    }

    fn forward_on(&self, port: u16) -> Option<Rc<Forward>> {
        self.forwards.borrow().iter().find(|(held, _)| *held == port).map(|(_, forward)| Rc::clone(forward))
    }

    fn is_current(&self, port: u16, forward: &Rc<Forward>) -> bool {
        self.forward_on(port).is_some_and(|held| Rc::ptr_eq(&held, forward))
    }

    pub fn forwards(&self) -> usize {
        self.forwards.borrow().len()
    }

    pub fn forward_ports(&self) -> Vec<u16> {
        self.forwards.borrow().iter().map(|(port, _)| *port).collect()
    }

    pub fn has_forwards(&self) -> bool {
        !self.forwards.borrow().is_empty()
    }

    pub fn query(&self, core: &Core, env: &mut impl Env, query: Query) -> Flow {
        core.stats.dns.bump();
        let question = &query.question;
        let own = if question.class == CLASS_IN && core.config.has_tunnel {
            env.tunnel_resolve(&question.name.to_lowercase())?
        } else {
            TunnelName::Undefined
        };
        let exit = if own == TunnelName::Undefined && question.kind != TYPE_AAAA && core.config.has_tunnel {
            env.tunnel_exit_dns()?
        } else {
            None
        };
        if let Some(servers) = exit {
            return self.start_forward(core, env, query, servers);
        }
        self.answer_own_or_backend(core, env, query, own)
    }

    fn answer_own_or_backend(&self, core: &Core, env: &mut impl Env, query: Query, own: TunnelName) -> Flow {
        let kind = query.question.kind;
        match own {
            TunnelName::Unknown => Self::send_response(core, env, &query, RCODE_SERVFAIL, &[]),
            TunnelName::Empty => Self::send_response(core, env, &query, RCODE_NXDOMAIN, &[]),
            TunnelName::Addresses(addresses) => {
                let wanted = if kind == TYPE_A { addresses } else { Vec::new() };
                Self::send_response(core, env, &query, RCODE_OK, &wanted)
            }
            TunnelName::Undefined if kind == TYPE_A && query.question.class == CLASS_IN => {
                self.lookup(core, env, query)
            }
            TunnelName::Undefined => Self::send_response(core, env, &query, RCODE_OK, &[]),
        }
    }

    fn lookup(&self, core: &Core, env: &mut impl Env, query: Query) -> Flow {
        if self.lookups.borrow().len() >= MAX_LOOKUPS {
            return Self::send_response(core, env, &query, RCODE_SERVFAIL, &[]);
        }
        let token = core.token();
        let name = query.question.name.clone();
        self.lookups.borrow_mut().insert(token, query);
        env.lookup(token, &name).inspect_err(|_| {
            self.lookups.borrow_mut().remove(&token);
            core.release_token(token);
        })
    }

    pub fn lookup_done(&self, core: &Core, env: &mut impl Env, token: Token, result: &LookupResult) -> Flow {
        let pending = self.lookups.borrow_mut().remove(&token);
        core.release_token(token);
        match pending {
            Some(query) => Self::finish_lookup(core, env, &query, result),
            None => Ok(()),
        }
    }

    fn finish_lookup(core: &Core, env: &mut impl Env, query: &Query, result: &LookupResult) -> Flow {
        match result {
            LookupResult::Addresses(addresses) if addresses.is_empty() => {
                Self::send_response(core, env, query, RCODE_NXDOMAIN, &[])
            }
            LookupResult::Addresses(addresses) => Self::send_response(core, env, query, RCODE_OK, addresses),
            LookupResult::NotFound => Self::send_response(core, env, query, RCODE_NXDOMAIN, &[]),
            LookupResult::ServerFailure(message) => {
                env.log(&format!("{PREFIX} dns {}: {message}", query.question.name))?;
                Self::send_response(core, env, query, RCODE_SERVFAIL, &[])
            }
        }
    }

    fn send_response(core: &Core, env: &mut impl Env, query: &Query, rcode: u16, addresses: &[u32]) -> Flow {
        let reply = response(query, rcode, addresses);
        core.send_udp(env, (query.destination, DNS_PORT, query.source, query.source_port), &reply, None)
    }

    fn resume(&self, core: &Core, env: &mut impl Env, query: Query, reply: Option<Vec<u8>>) -> Flow {
        let token = core.token();
        self.resumed.borrow_mut().insert(token, (query, reply));
        env.defer(token).inspect_err(|_| {
            self.resumed.borrow_mut().remove(&token);
            core.release_token(token);
        })
    }

    pub fn resumed(&self, core: &Core, env: &mut impl Env, token: Token) -> Flow {
        let pending = self.resumed.borrow_mut().remove(&token);
        core.release_token(token);
        let Some((query, reply)) = pending else {
            return Ok(());
        };
        if let Some(reply) = reply {
            core.tunnel_stats.dns_forwarded.bump();
            core.send_udp(env, (query.destination, DNS_PORT, query.source, query.source_port), &reply, None)
        } else {
            core.tunnel_stats.dns_failed.bump();
            Self::send_response(core, env, &query, RCODE_SERVFAIL, &[])
        }
    }

    fn pick_port(&self, env: &mut impl Env) -> Flow<u16> {
        let mut port = 0;
        for _ in 0..PORT_ATTEMPTS {
            if port != 0 && self.forward_at(port).is_none() {
                break;
            }
            let offset = u16::try_from(truncated(env.random()? * FORWARD_PORT_SPAN)).unwrap_or_default();
            port = FORWARD_PORT_BASE.saturating_add(offset);
        }
        Ok(port)
    }

    fn start_forward(&self, core: &Core, env: &mut impl Env, query: Query, servers: Vec<Resolver>) -> Flow {
        if servers.is_empty() || env.tunnel_ipv4()? == 0 || self.forwards() >= FORWARD_MAX {
            return self.resume(core, env, query, None);
        }
        let port = self.pick_port(env)?;
        if self.forward_at(port).is_some() {
            return self.resume(core, env, query, None);
        }
        let id = be16(&query.data, 0).unwrap_or_default();
        let forward = Rc::new(Forward {
            id,
            servers,
            next_index: Cell::new(FIRST_FORWARD_INDEX),
            timer: Cell::new(None),
            query,
        });
        self.forwards.borrow_mut().push((port, Rc::clone(&forward)));
        self.next_server(core, env, port, &forward)
    }

    fn next_server(&self, core: &Core, env: &mut impl Env, port: u16, forward: &Rc<Forward>) -> Flow {
        loop {
            if !self.is_current(port, forward) {
                return Ok(());
            }
            let index = forward.next_index.get();
            let Some(server) = forward.servers.get(index).copied() else {
                return self.finish_forward(core, env, port, None);
            };
            forward.next_index.set(index + 1);
            let packet = Self::forward_packet(core, env, port, server, &forward.query.data)?;
            if !env.tunnel_send(&packet)? {
                continue;
            }
            core.tunnel_stats.tx.bump();
            core.tunnel_stats.tx_bytes.add(widen(packet.len()));
            forward.timer.set(Some(core.arm(env, TimerOwner::DnsForward(port), FORWARD_MS)?));
            return Ok(());
        }
    }

    fn forward_packet(
        core: &Core,
        env: &mut impl Env,
        port: u16,
        server: Resolver,
        query: &[u8],
    ) -> Flow<Vec<u8>> {
        let tunnel_address = env.tunnel_ipv4()?;
        let frame =
            core.udp_frame((tunnel_address, port, server.address, server.port), query, core.guest_mac());
        Ok(sub(&frame, ETH_HEADER, frame.len()).to_vec())
    }

    pub fn timer_fired(&self, core: &Core, env: &mut impl Env, port: u16) -> Flow {
        let Some(forward) = self.forward_on(port) else {
            return Ok(());
        };
        forward.timer.set(None);
        self.next_server(core, env, port, &forward)
    }

    fn finish_forward(&self, core: &Core, env: &mut impl Env, port: u16, reply: Option<Vec<u8>>) -> Flow {
        let Some(at) = self.forward_at(port) else {
            return Ok(());
        };
        let (_, forward) = self.forwards.borrow_mut().remove(at);
        if let Some(timer) = forward.timer.take() {
            core.disarm(env, timer)?;
        }
        let query = forward.query.clone();
        self.resume(core, env, query, reply)
    }

    pub fn clear_forwards(&self, core: &Core, env: &mut impl Env) -> Flow {
        let cleared = std::mem::take(&mut *self.forwards.borrow_mut());
        for (_, forward) in cleared {
            if let Some(timer) = forward.timer.take() {
                core.disarm(env, timer)?;
            }
        }
        Ok(())
    }

    pub fn accept_reply(&self, core: &Core, env: &mut impl Env, packet: &[u8], source: u32) -> Flow<bool> {
        let header =
            usize::from(packet.first().copied().unwrap_or_default() & IP_HEADER_WORDS_MASK) * IP_WORD_BYTES;
        if packet.len() < header + UDP_HEADER || be16(packet, IP_FRAGMENT_AT)? & FRAGMENT_MASK != 0 {
            return Ok(false);
        }
        let source_port = be16(packet, header)?;
        let destination_port = be16(packet, header + UDP_DPORT)?;
        let destination = be32(packet, IP_DESTINATION_AT)?;
        let Some(forward) = self.forward_on(destination_port) else {
            return Ok(false);
        };
        if destination != env.tunnel_ipv4()? {
            return Ok(false);
        }
        let end = packet.len().min(header + usize::from(be16(packet, header + UDP_LENGTH)?));
        let message = sub(packet, header + UDP_HEADER, end);
        let from_server =
            forward.servers.iter().any(|server| server.address == source && server.port == source_port);
        let answers = message.len() >= HEADER
            && be16(message, 0)? == forward.id
            && message.get(FLAGS_AT).copied().unwrap_or_default() & RESPONSE_BIT != 0
            && from_server;
        if answers {
            core.tunnel_stats.rx.bump();
            core.tunnel_stats.rx_bytes.add(widen(packet.len()));
            self.finish_forward(core, env, destination_port, Some(message.to_vec()))?;
        }
        Ok(true)
    }
}
