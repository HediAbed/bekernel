use std::sync::Arc;
use std::time::Instant;

use crate::abi::{GuestMemory, ThreadBound};
use crate::health::Health;
use wasmtime::StoreLimits;

use crate::jit::{self, JitState};
use crate::log::Logger;
use crate::machine::Machine;
use crate::scheduler::{SharedSwitch, SwitchHost};
use crate::smp::SmpPool;
use crate::unwind::Unwind;

#[derive(Debug)]
pub struct HostState {
    pub switch: SharedSwitch,
    pub guest: GuestMemory,
    pub jit: JitState,
    pub log: Logger,
    pub health: Arc<Health>,
    pub cpu: u32,
    pub cpus: u32,
    pub epoch: Instant,
    pub pool: Option<Arc<SmpPool>>,
    pub limits: StoreLimits,
    machine: Option<ThreadBound<Machine>>,
}

impl SwitchHost for HostState {
    fn switch_state(&self) -> SharedSwitch {
        self.switch.clone()
    }
}

pub struct CpuParts {
    pub switch: SharedSwitch,
    pub guest: GuestMemory,
    pub jit: JitState,
    pub log: Logger,
    pub health: Arc<Health>,
    pub cpu: u32,
    pub cpus: u32,
    pub epoch: Instant,
    pub pool: Option<Arc<SmpPool>>,
}

impl CpuParts {
    #[must_use]
    pub fn detached(log: Logger, health: Arc<Health>) -> Self {
        Self {
            switch: SharedSwitch::default(),
            guest: GuestMemory::empty(),
            jit: JitState::detached(),
            log,
            health,
            cpu: 0,
            cpus: 1,
            epoch: Instant::now(),
            pool: None,
        }
    }
}

impl HostState {
    #[must_use]
    pub fn new(parts: CpuParts, machine: Option<Machine>) -> Self {
        let limits = jit::store_limits(parts.jit.is_shared());
        Self {
            switch: parts.switch,
            guest: parts.guest,
            jit: parts.jit,
            log: parts.log,
            health: parts.health,
            cpu: parts.cpu,
            cpus: parts.cpus,
            epoch: parts.epoch,
            pool: parts.pool,
            limits,
            machine: machine.map(ThreadBound::new),
        }
    }

    pub fn machine(&mut self) -> Result<&mut Machine, Unwind> {
        let cpu = self.cpu;
        match self.machine.as_mut() {
            Some(bound) => bound.get_mut().map_err(|error| Unwind::Fatal(error.to_string())),
            None => Err(Unwind::Fatal(format!(
                "the kernel called a device import on CPU {cpu}, which only CPU 0 serves"
            ))),
        }
    }

    pub fn watch(&mut self) -> Result<(), Unwind> {
        if self.cpu != 0 {
            return self.alive();
        }
        match self.machine.as_mut() {
            Some(bound) => {
                bound.get_mut().map_err(|error| Unwind::Fatal(error.to_string()))?.pump()?;
                Ok(())
            }
            None => Ok(()),
        }
    }

    pub fn alive(&self) -> Result<(), Unwind> {
        if self.health.is_stopping() {
            Err(Unwind::Stopped(crate::events::StopRequest {
                code: 0,
                reason: "the machine stopped".to_owned(),
            }))
        } else {
            Ok(())
        }
    }
}
