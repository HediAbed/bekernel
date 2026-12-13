use device_net_stack::{ConnId, FlowId, Token};

use super::event::NetEvent;

pub trait NetPlatform {
    fn now_ms(&mut self) -> f64;
    fn random(&mut self) -> Option<f64>;
    fn log(&mut self, message: &str);
    fn tcp_connect(&mut self, conn: ConnId, host: &str, port: u16);
    fn tcp_write(&mut self, conn: ConnId, data: &[u8]);
    fn tcp_end(&mut self, conn: ConnId);
    fn tcp_destroy(&mut self, conn: ConnId);
    fn tcp_pause(&mut self, conn: ConnId);
    fn tcp_resume(&mut self, conn: ConnId);
    fn tcp_buffered(&mut self, conn: ConnId) -> u32;
    fn udp_open(&mut self, flow: FlowId, host: &str, port: u16);
    fn udp_send(&mut self, flow: FlowId, data: &[u8]);
    fn udp_close(&mut self, flow: FlowId);
    fn lookup(&mut self, token: Token, name: &str);
    fn destroy_sockets(&mut self);

    fn take_events(&mut self) -> Vec<NetEvent> {
        Vec::new()
    }

    fn next_deadline_in(&self, _now: f64) -> Option<u64> {
        None
    }

    fn expire(&mut self, _now: f64) {}
}
