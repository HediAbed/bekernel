use std::rc::Rc;

use host_browser::{BrowserNet, BrowserPlatform, SocketEvent, SocketSink};
use host_core::{IRQ_NET, NetDevice, SocketId};

use crate::abi::with_machine;
use crate::alarm::Alarm;
use crate::machine::Machine;
use crate::wait::wait_then;

#[derive(Debug)]
pub struct NetworkPort {
    platform: Rc<BrowserPlatform>,
    device: NetDevice<BrowserNet>,
    alarm: Alarm,
}

fn socket_sink() -> SocketSink {
    Rc::new(|socket, event| with_machine(|machine| machine.network_socket_event(socket, event)))
}

impl NetworkPort {
    #[must_use]
    pub fn new(platform: &Rc<BrowserPlatform>, urls: Vec<String>) -> Self {
        let net = BrowserNet::new(platform, urls, socket_sink());
        Self { platform: Rc::clone(platform), device: NetDevice::new(net), alarm: Alarm::default() }
    }

    pub fn init(&mut self, address: u64) -> i64 {
        let mut host = self.platform.host(Some(IRQ_NET));
        self.device.init(&mut host, address)
    }

    pub fn send(&mut self, address: u64, length: i64) -> i64 {
        let mut host = self.platform.host(Some(IRQ_NET));
        let sent = self.device.send(&mut host, address, length);
        self.schedule();
        sent
    }

    #[must_use]
    pub fn rx_len(&self) -> i64 {
        self.device.rx_len()
    }

    pub fn recv(&mut self, address: u64, max: i64) -> i64 {
        let mut host = self.platform.host(Some(IRQ_NET));
        self.device.recv(&mut host, address, max)
    }

    pub fn socket_event(&mut self, socket: SocketId, event: SocketEvent) {
        let mut host = self.platform.host(Some(IRQ_NET));
        self.device.with_platform(&mut host, |net| net.socket_event(socket, event));
        self.schedule();
    }

    pub fn wake(&mut self) {
        self.alarm.fired();
        let mut host = self.platform.host(Some(IRQ_NET));
        self.device.poll_timers(&mut host);
        self.schedule();
    }

    pub fn close(&mut self) {
        let mut host = self.platform.host(Some(IRQ_NET));
        self.device.close(&mut host);
    }

    fn schedule(&mut self) {
        let now = self.platform.monotonic_ms();
        let wanted = self.device.next_timer_in().map(|delay| now.saturating_add(delay));
        if let Some(deadline) = self.alarm.request(wanted) {
            wait_then(&self.platform, deadline.saturating_sub(now), Machine::network_wake);
        }
    }
}
