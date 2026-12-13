use host_core::{LocalRing, SoundPort, SoundWriter};

use crate::link::DeviceLink;

#[derive(Debug)]
pub struct SoundHostDevice {
    port: SoundPort<LocalRing>,
    link: DeviceLink,
}

impl SoundHostDevice {
    #[must_use]
    pub fn new(link: DeviceLink, ring: SoundWriter) -> Self {
        Self { port: SoundPort::new(ring), link }
    }

    #[must_use]
    pub fn init(&self) -> i64 {
        self.port.init()
    }

    pub fn event(&mut self, code: u32, rate: u32, channels: u32, format: u32) {
        self.port.event(code, rate, channels, format);
    }

    pub fn write(&mut self, address: u64, bytes: u64) -> i64 {
        self.port.write(&mut self.link, address, bytes)
    }
}
