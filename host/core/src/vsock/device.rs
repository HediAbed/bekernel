use device_kit::Host;
use device_kit::errno::{EFAULT, ENODEV};
use device_vsock::VsockDevice;

use super::endpoint::{Endpoint, Listener};
use super::peer::{ConnectionKey, Peer};

const OFFERED: i32 = 0;
const ACCEPTED: i32 = 0;
pub const FORGOTTEN: i32 = 0;

fn failure(errno: i64) -> i32 {
    i32::try_from(errno).map_or(i32::MIN, |errno| -errno)
}

#[derive(Debug)]
pub struct VsockHostDevice<P> {
    device: VsockDevice,
    endpoint: Endpoint<P>,
}

impl<P: Peer> Default for VsockHostDevice<P> {
    fn default() -> Self {
        Self { device: VsockDevice::new(true), endpoint: Endpoint::new() }
    }
}

impl<P: Peer> VsockHostDevice<P> {
    pub fn listen(&mut self, port: u32, listener: Listener<P>) {
        self.endpoint.listen(port, listener);
    }

    fn deliver_outbox(&mut self, host: &mut impl Host) {
        for packet in self.endpoint.take_outbox() {
            self.device.deliver(host, packet);
        }
    }

    pub fn init(&mut self, guest_cid: u32, receive_max: u32) -> i32 {
        if !self.device.init(guest_cid, receive_max) {
            return failure(ENODEV);
        }
        self.endpoint.device_ready(self.device.guest_cid(), self.device.rx_max());
        OFFERED
    }

    pub fn send(&mut self, host: &mut impl Host, header: u64, payload: u64, length: u32, now: u64) -> i32 {
        match self.device.send(host, header, payload, length) {
            Ok(packet) => {
                self.endpoint.receive(&packet, now);
                self.deliver_outbox(host);
                ACCEPTED
            }
            Err(error) => failure(error.errno()),
        }
    }

    #[must_use]
    pub fn rx_len(&self) -> i32 {
        i32::try_from(self.device.rx_len()).unwrap_or(i32::MAX)
    }

    pub fn recv(&mut self, host: &mut impl Host, buffer: u64, max: u32) -> i32 {
        match self.device.recv(host, buffer, max) {
            Ok(length) => i32::try_from(length).unwrap_or(i32::MAX),
            Err(_) => failure(EFAULT),
        }
    }

    pub fn connect(&mut self, host: &mut impl Host, port: u32, timeout_ms: u64, peer: P, now: u64) {
        self.endpoint.connect(port, timeout_ms, peer, now);
        self.deliver_outbox(host);
    }

    pub fn write(&mut self, host: &mut impl Host, key: ConnectionKey, bytes: Vec<u8>, now: u64) {
        self.endpoint.write(key, bytes, now);
        self.deliver_outbox(host);
    }

    pub fn consumed(&mut self, host: &mut impl Host, key: ConnectionKey, bytes: usize) {
        self.endpoint.consumed(key, bytes);
        self.deliver_outbox(host);
    }

    pub fn close(&mut self, host: &mut impl Host, key: ConnectionKey, now: u64) {
        self.endpoint.close(key, now);
        self.deliver_outbox(host);
    }

    pub fn tick(&mut self, host: &mut impl Host, now: u64) {
        self.endpoint.tick(now);
        self.deliver_outbox(host);
    }

    #[must_use]
    pub fn next_deadline(&self) -> Option<u64> {
        self.endpoint.next_deadline()
    }

    pub fn shutdown(&mut self) {
        self.endpoint.shutdown();
        self.device.close();
    }
}
