use std::collections::HashMap;
use std::time::Instant;

use device_net_stack::{ConnId, FlowId, Token};
use host_core::{NetPlatform, unit_interval};

use super::egress::Egress;
use super::sockets::{TcpLink, UdpLink, lookup};
use crate::events::Remote;
use crate::log::Logger;

const MILLISECONDS_PER_SECOND: f64 = 1000.0;

#[derive(Debug)]
pub struct NativePlatform {
    tcp: HashMap<ConnId, TcpLink>,
    udp: HashMap<FlowId, UdpLink>,
    remote: Remote,
    log: Logger,
    egress: Egress,
    started: Instant,
}

impl NativePlatform {
    #[must_use]
    pub fn new(remote: Remote, log: Logger, egress: Egress) -> Self {
        Self { tcp: HashMap::new(), udp: HashMap::new(), remote, log, egress, started: Instant::now() }
    }

    pub fn consumed(&self, conn: ConnId, bytes: usize) {
        if let Some(link) = self.tcp.get(&conn) {
            link.consumed(bytes);
        }
    }
}

fn random_unit() -> Option<f64> {
    let mut bytes = [0_u8; size_of::<u64>()];
    crate::entropy::fill(&mut bytes).ok()?;
    Some(unit_interval(u64::from_le_bytes(bytes)))
}

impl NetPlatform for NativePlatform {
    fn now_ms(&mut self) -> f64 {
        self.started.elapsed().as_secs_f64() * MILLISECONDS_PER_SECOND
    }

    fn random(&mut self) -> Option<f64> {
        random_unit()
    }

    fn log(&mut self, message: &str) {
        self.log.line(message);
    }

    fn tcp_connect(&mut self, conn: ConnId, host: &str, port: u16) {
        let link = TcpLink::connect(conn, host, port, &self.remote, &self.egress);
        if let Some(replaced) = self.tcp.insert(conn, link) {
            replaced.destroy();
        }
    }

    fn tcp_write(&mut self, conn: ConnId, data: &[u8]) {
        if let Some(link) = self.tcp.get(&conn) {
            link.write(data);
        }
    }

    fn tcp_end(&mut self, conn: ConnId) {
        if let Some(link) = self.tcp.get(&conn) {
            link.end();
        }
    }

    fn tcp_destroy(&mut self, conn: ConnId) {
        if let Some(link) = self.tcp.remove(&conn) {
            link.destroy();
        }
    }

    fn tcp_pause(&mut self, conn: ConnId) {
        if let Some(link) = self.tcp.get(&conn) {
            link.pause();
        }
    }

    fn tcp_resume(&mut self, conn: ConnId) {
        if let Some(link) = self.tcp.get(&conn) {
            link.resume();
        }
    }

    fn tcp_buffered(&mut self, conn: ConnId) -> u32 {
        self.tcp.get(&conn).map_or(0, |link| u32::try_from(link.buffered()).unwrap_or(u32::MAX))
    }

    fn udp_open(&mut self, flow: FlowId, host: &str, port: u16) {
        let link = UdpLink::open(flow, host, port, &self.remote, &self.egress);
        if let Some(replaced) = self.udp.insert(flow, link) {
            replaced.close();
        }
    }

    fn udp_send(&mut self, flow: FlowId, data: &[u8]) {
        if let Some(link) = self.udp.get(&flow) {
            link.send(data);
        }
    }

    fn udp_close(&mut self, flow: FlowId) {
        if let Some(link) = self.udp.remove(&flow) {
            link.close();
        }
    }

    fn lookup(&mut self, token: Token, name: &str) {
        lookup(token, name, &self.remote, &self.egress);
    }

    fn destroy_sockets(&mut self) {
        for (_, link) in self.tcp.drain() {
            link.destroy();
        }
        for (_, link) in self.udp.drain() {
            link.close();
        }
    }
}
