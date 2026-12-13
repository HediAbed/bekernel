use crate::flow::Flow;
use crate::ids::{ConnId, FlowId, TimerId, Token};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloseCause {
    Clean,
    Refused,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TunnelName {
    Undefined,
    Unknown,
    Empty,
    Addresses(Vec<u32>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Resolver {
    pub address: u32,
    pub port: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Egress {
    Dropped,
    FragmentationNeeded,
    Packets { packets: Vec<Vec<u8>>, segmented: bool, fragmented: bool },
}

pub trait Runtime {
    fn now_ms(&mut self) -> Flow<f64>;
    fn random(&mut self) -> Flow<f64>;
    fn emit(&mut self, frame: Vec<u8>) -> Flow;
    fn log(&mut self, message: &str) -> Flow;
    fn timer_arm(&mut self, timer: TimerId, delay_ms: u32) -> Flow;
    fn timer_arm_repeating(&mut self, timer: TimerId, period_ms: u32) -> Flow;
    fn timer_clear(&mut self, timer: TimerId) -> Flow;
    fn defer(&mut self, token: Token) -> Flow;
}

pub trait Backend {
    fn tcp_connect(&mut self, conn: ConnId, host: &str, port: u16) -> Flow;
    fn tcp_write(&mut self, conn: ConnId, data: &[u8]) -> Flow;
    fn tcp_end(&mut self, conn: ConnId) -> Flow;
    fn tcp_destroy(&mut self, conn: ConnId) -> Flow;
    fn tcp_pause(&mut self, conn: ConnId) -> Flow;
    fn tcp_resume(&mut self, conn: ConnId) -> Flow;
    fn tcp_buffered(&mut self, conn: ConnId) -> Flow<u32>;
    fn udp_supported(&mut self) -> Flow<bool>;
    fn udp_open(&mut self, flow: FlowId, host: &str, port: u16) -> Flow;
    fn udp_send(&mut self, flow: FlowId, data: &[u8]) -> Flow;
    fn udp_close(&mut self, flow: FlowId) -> Flow;
    fn lookup(&mut self, token: Token, name: &str) -> Flow;
    fn ping_supported(&mut self) -> Flow<bool>;
    fn ping(&mut self, token: Token, host: &str) -> Flow;
}

pub trait Tunnel {
    fn tunnel_ipv4(&mut self) -> Flow<u32>;
    fn tunnel_guest_address(&mut self) -> Flow<u32>;
    fn tunnel_mtu(&mut self) -> Flow<u32>;
    fn tunnel_routes(&mut self, destination: u32) -> Flow<bool>;
    fn tunnel_guest_reset(&mut self) -> Flow;
    fn tunnel_resolve(&mut self, name: &str) -> Flow<TunnelName>;
    fn tunnel_exit_dns(&mut self) -> Flow<Option<Vec<Resolver>>>;
    fn tunnel_send(&mut self, packet: &[u8]) -> Flow<bool>;
    fn tunnel_egress(&mut self, packet: &[u8], tunnel_address: u32, mtu: u32) -> Flow<Egress>;
    fn tunnel_note(&mut self, packet: &[u8]) -> Flow;
    fn tunnel_ingress(&mut self, packet: &mut [u8], tunnel_address: u32, guest: u32, mtu: u32) -> Flow<bool>;
    fn tunnel_pass(&mut self, packet: &mut [u8], tunnel_address: u32, mtu: u32) -> Flow<bool>;
    fn tunnel_rewritten(&mut self, packet: &[u8]) -> Flow<bool>;
}

pub trait Env: Runtime + Backend + Tunnel {}

impl<T: Runtime + Backend + Tunnel> Env for T {}
