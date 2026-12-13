use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use crate::block_device::BlockDevices;
use crate::display::{DisplayRequest, frame_of, mode_of};
use crate::events::HostEvent;
use crate::health::Health;
use crate::input_device::InputHostDevice;
use crate::interrupts::Interrupts;
use crate::net::NetHostDevice;
use crate::sound::SoundHostDevice;
use crate::unwind::Unwind;
use crate::virtio::VirtioBus;
use crate::vsock_device::VsockHostDevice;
use crate::wasi_device::WasiDevice;

const TICK: Duration = Duration::from_millis(50);

pub struct OptionalDevices {
    pub virtio: Option<VirtioBus>,
    pub input: Option<InputHostDevice>,
    pub net: Option<NetHostDevice>,
    pub sound: Option<SoundHostDevice>,
}

#[derive(Debug)]
pub struct Machine {
    pub interrupts: Arc<Interrupts>,
    pub health: Arc<Health>,
    pub wasi: WasiDevice,
    pub block: BlockDevices,
    pub vsock: VsockHostDevice,
    pub virtio: Option<VirtioBus>,
    pub input: Option<InputHostDevice>,
    pub net: Option<NetHostDevice>,
    pub sound: Option<SoundHostDevice>,
    events: Receiver<HostEvent>,
    last_tick: Instant,
}

pub struct RequiredDevices {
    pub wasi: WasiDevice,
    pub block: BlockDevices,
    pub vsock: VsockHostDevice,
}

impl Machine {
    #[must_use]
    pub fn new(
        interrupts: Arc<Interrupts>,
        health: Arc<Health>,
        events: Receiver<HostEvent>,
        required: RequiredDevices,
        optional: OptionalDevices,
    ) -> Self {
        Self {
            interrupts,
            health,
            wasi: required.wasi,
            block: required.block,
            vsock: required.vsock,
            virtio: optional.virtio,
            input: optional.input,
            net: optional.net,
            sound: optional.sound,
            events,
            last_tick: Instant::now(),
        }
    }

    fn display(&mut self, request: DisplayRequest) {
        let bus = self.virtio.as_mut();
        match request {
            DisplayRequest::Frame(reply) => {
                let _ = reply.send(bus.and_then(|bus| frame_of(bus)));
            }
            DisplayRequest::Mode(reply) => {
                let _ = reply.send(bus.and_then(|bus| mode_of(bus)));
            }
            DisplayRequest::Resize(size) => {
                if let Some(bus) = bus {
                    bus.resize_display(size);
                }
            }
        }
    }

    fn handle(&mut self, event: HostEvent, now: Instant) -> Option<crate::events::StopRequest> {
        match event {
            HostEvent::Stop(request) => return Some(request),
            HostEvent::Vsock(command) => self.vsock.command(command, now),
            HostEvent::Net(event) => {
                if let Some(net) = self.net.as_mut() {
                    net.handle(event);
                }
            }
            HostEvent::Display(request) => self.display(request),
            HostEvent::Input(command) => {
                if let Some(input) = self.input.as_mut() {
                    input.apply(command);
                }
            }
        }
        None
    }

    pub fn pump(&mut self) -> Result<bool, Unwind> {
        self.interrupts.take_attention();
        let now = Instant::now();
        let mut worked = false;
        let mut stop = None;
        while let Ok(event) = self.events.try_recv() {
            worked = true;
            stop = self.handle(event, now).or(stop);
        }
        if let Some(net) = self.net.as_mut() {
            net.poll_timers();
        }
        if now.saturating_duration_since(self.last_tick) >= TICK {
            self.last_tick = now;
            self.vsock.tick(now);
        }
        worked |= self.interrupts.deliver();
        if let Some(message) = self.health.take_failure() {
            return Err(Unwind::Fatal(message));
        }
        if let Some(code) = self.health.take_exit() {
            return Err(Unwind::Exit(code));
        }
        match stop {
            Some(request) => Err(Unwind::Stopped(request)),
            None => Ok(worked),
        }
    }

    fn idle_limit(&mut self) -> Duration {
        self.net.as_mut().and_then(NetHostDevice::next_timer_in).map_or(TICK, |timer| timer.min(TICK))
    }

    pub fn wait_for_work(&mut self, timeout: Duration) -> Result<(), Unwind> {
        let deadline = Instant::now() + timeout;
        loop {
            if self.pump()? || self.interrupts.word_is_raised() {
                return Ok(());
            }
            let now = Instant::now();
            let left = deadline.saturating_duration_since(now);
            if left.is_zero() {
                return Ok(());
            }
            let limit = self.idle_limit();
            self.interrupts.idle(left.min(limit));
        }
    }

    pub fn shutdown(&mut self) -> std::io::Result<()> {
        if let Some(net) = self.net.as_mut() {
            net.close();
        }
        self.vsock.shutdown();
        self.block.flush_all()
    }
}
