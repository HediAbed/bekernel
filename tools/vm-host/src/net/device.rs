use std::time::Duration;

use egress_policy::Policy;
use host_core::{NetDevice, NetEvent};

use super::egress::{Egress, MAX_SOCKET_THREADS};
use super::platform::NativePlatform;
use crate::events::Remote;
use crate::link::DeviceLink;
use crate::log::Logger;

#[derive(Debug)]
pub struct NetHostDevice {
    device: NetDevice<NativePlatform>,
    link: DeviceLink,
}

impl NetHostDevice {
    #[must_use]
    pub fn new(link: DeviceLink, remote: Remote, log: Logger, policy: Policy) -> Self {
        let platform = NativePlatform::new(remote, log, Egress::new(policy, MAX_SOCKET_THREADS));
        Self { device: NetDevice::new(platform), link }
    }

    pub fn init(&mut self, address: u64) -> i64 {
        self.device.init(&mut self.link, address)
    }

    pub fn send(&mut self, address: u64, length: i64) -> i64 {
        self.device.send(&mut self.link, address, length)
    }

    #[must_use]
    pub fn rx_len(&self) -> i64 {
        self.device.rx_len()
    }

    pub fn recv(&mut self, address: u64, max: i64) -> i64 {
        self.device.recv(&mut self.link, address, max)
    }

    pub fn handle(&mut self, event: NetEvent) {
        if let NetEvent::TcpData(id, data) = &event {
            let (id, length) = (*id, data.len());
            self.device.with_platform(&mut self.link, |platform| platform.consumed(id, length));
        }
        self.device.handle(&mut self.link, event);
    }

    pub fn poll_timers(&mut self) {
        self.device.poll_timers(&mut self.link);
    }

    #[must_use]
    pub fn next_timer_in(&mut self) -> Option<Duration> {
        self.device.next_timer_in().map(Duration::from_millis)
    }

    pub fn close(&mut self) {
        self.device.close(&mut self.link);
    }
}
