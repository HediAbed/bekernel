use std::time::Instant;

use host_core::{ConnectionKey, FORGOTTEN, Listener, VsockHostDevice as CoreDevice};

use crate::link::DeviceLink;
use crate::vsock::{ChannelPeer, VsockCommand};

#[derive(Debug)]
pub struct VsockHostDevice {
    device: CoreDevice<ChannelPeer>,
    link: DeviceLink,
    started: Instant,
}

impl VsockHostDevice {
    #[must_use]
    pub fn new(link: DeviceLink) -> Self {
        Self { device: CoreDevice::default(), link, started: Instant::now() }
    }

    fn milliseconds(&self, now: Instant) -> u64 {
        u64::try_from(now.saturating_duration_since(self.started).as_millis()).unwrap_or(u64::MAX)
    }

    pub fn listen(&mut self, port: u32, listener: Listener<ChannelPeer>) {
        self.device.listen(port, listener);
    }

    pub fn init(&mut self, guest_cid: u32, receive_max: u32) -> i32 {
        self.device.init(guest_cid, receive_max)
    }

    pub fn send(&mut self, header: u64, payload: u64, length: u32) -> i32 {
        let now = self.milliseconds(Instant::now());
        self.device.send(&mut self.link, header, payload, length, now)
    }

    #[must_use]
    pub fn rx_len(&self) -> i32 {
        self.device.rx_len()
    }

    pub fn recv(&mut self, buffer: u64, max: u32) -> i32 {
        self.device.recv(&mut self.link, buffer, max)
    }

    #[must_use]
    pub const fn keep() -> i32 {
        FORGOTTEN
    }

    pub fn command(&mut self, command: VsockCommand, now: Instant) {
        let now = self.milliseconds(now);
        match command {
            VsockCommand::Connect { port, timeout, chunks, reply, window } => {
                let timeout_ms = u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX);
                let peer = ChannelPeer::connecting(chunks, window, reply);
                self.device.connect(&mut self.link, port, timeout_ms, peer, now);
            }
            VsockCommand::Write { key, bytes } => self.write(key, bytes, now),
            VsockCommand::Consumed { key, bytes } => self.device.consumed(&mut self.link, key, bytes),
            VsockCommand::Close { key } => self.device.close(&mut self.link, key, now),
        }
    }

    fn write(&mut self, key: ConnectionKey, bytes: Vec<u8>, now: u64) {
        self.device.write(&mut self.link, key, bytes, now);
    }

    pub fn tick(&mut self, now: Instant) {
        let now = self.milliseconds(now);
        self.device.tick(&mut self.link, now);
    }

    pub fn shutdown(&mut self) {
        self.device.shutdown();
    }
}
