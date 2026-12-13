use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use crate::display::DisplayRequest;
use crate::input_device::InputCommand;
use crate::interrupts::Interrupts;
use crate::vsock::VsockCommand;
use host_core::NetEvent;

#[derive(Debug)]
pub enum HostEvent {
    Stop(StopRequest),
    Vsock(VsockCommand),
    Net(NetEvent),
    Display(DisplayRequest),
    Input(InputCommand),
}

#[derive(Debug, Clone)]
pub struct StopRequest {
    pub code: i32,
    pub reason: String,
}

#[derive(Debug, thiserror::Error)]
#[error("the virtual machine has stopped")]
pub struct MachineGone;

#[derive(Debug, Clone)]
pub struct Remote {
    events: Sender<HostEvent>,
    interrupts: Arc<Interrupts>,
}

impl Remote {
    pub fn send(&self, event: HostEvent) -> Result<(), MachineGone> {
        self.events.send(event).map_err(|_| MachineGone)?;
        self.interrupts.wake();
        Ok(())
    }

    pub fn stop(&self, request: StopRequest) -> Result<(), MachineGone> {
        self.send(HostEvent::Stop(request))
    }
}

#[must_use]
pub fn event_channel(interrupts: Arc<Interrupts>) -> (Remote, Receiver<HostEvent>) {
    let (events, receiver) = channel();
    (Remote { events, interrupts }, receiver)
}
