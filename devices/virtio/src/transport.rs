use std::collections::HashMap;

use device_kit::GuestFault;
use device_kit::errno::{EINVAL, ENODEV, ENOENT, ENOMEM};

use crate::chain::{Chain, PopError};
use crate::guest::Memory;
use crate::queue::{Geometry, Queue};

pub type QueueId = u32;

pub const VERSION_1: u64 = 1 << 32;
const STATUS_MASK: u32 = 0xff;
const STATUS_DRIVER_OK: u32 = 4;
const STATUS_NEEDS_RESET: u32 = 0x40;
const INTERRUPT_VRING: u32 = 1;
const INTERRUPT_CONFIG: u32 = 2;
const INTERRUPT_MASK: u32 = INTERRUPT_VRING | INTERRUPT_CONFIG;
const MAX_QUEUES: usize = 1 << 16;
const MAX_TRACKED_QUEUES: usize = 1 << 16;
const FIRST_ID: QueueId = 1;
const LAST_ID: QueueId = QueueId::MAX >> 1;
const NO_ID: QueueId = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TransportError {
    #[error("no such device")]
    NoDevice,
    #[error("no such queue")]
    NoQueue,
    #[error("invalid queue or features")]
    Invalid,
    #[error("no queue identity left")]
    Exhausted,
}

impl TransportError {
    #[must_use]
    pub const fn errno(self) -> i64 {
        match self {
            Self::NoDevice => ENODEV,
            Self::NoQueue => ENOENT,
            Self::Invalid => EINVAL,
            Self::Exhausted => ENOMEM,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusChange {
    NoDevice,
    Stored,
    Reset,
    Ready,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    pub notifies: u64,
    pub pushes: u64,
    pub interrupts: u64,
}

#[derive(Debug, Clone, Default)]
struct Device {
    status: u32,
    features: u64,
    isr: u32,
    queues: Vec<Option<QueueId>>,
}

#[derive(Debug, Clone, Default)]
pub struct Transport {
    devices: Vec<Device>,
    queues: HashMap<QueueId, Queue>,
    last_id: QueueId,
    probed: bool,
    stats: Stats,
}

fn slot(device: u32) -> usize {
    usize::try_from(device).unwrap_or(usize::MAX)
}

fn check_geometry(memory_size: u64, geometry: &Geometry, max: u32) -> Result<(), TransportError> {
    if geometry.num > max || !geometry.num.is_power_of_two() || !geometry.fits(memory_size) {
        return Err(TransportError::Invalid);
    }
    Ok(())
}

impl Transport {
    pub fn add_device(&mut self) {
        self.devices.push(Device::default());
    }

    pub fn probe(&mut self) {
        self.probed = true;
    }

    #[must_use]
    pub fn probed(&self) -> bool {
        self.probed
    }

    #[must_use]
    pub fn stats(&self) -> Stats {
        self.stats
    }

    #[must_use]
    pub fn offered(features: u64) -> u64 {
        features | VERSION_1
    }

    fn device(&self, device: u32) -> Option<&Device> {
        self.devices.get(slot(device))
    }

    fn device_mut(&mut self, device: u32) -> Option<&mut Device> {
        self.devices.get_mut(slot(device))
    }

    #[must_use]
    pub fn status(&self, device: u32) -> u32 {
        self.device(device).map_or(0, |device| device.status)
    }

    #[must_use]
    pub fn features(&self, device: u32) -> u64 {
        self.device(device).map_or(0, |device| device.features)
    }

    #[must_use]
    pub fn isr(&self, device: u32) -> u32 {
        self.device(device).map_or(0, |device| device.isr)
    }

    pub fn set_features(&mut self, device: u32, offered: u64, requested: u64) -> Result<(), TransportError> {
        let device = self.device_mut(device).ok_or(TransportError::NoDevice)?;
        if requested & !Self::offered(offered) != 0 {
            return Err(TransportError::Invalid);
        }
        device.features = requested;
        Ok(())
    }

    fn kill_all(&mut self, device: u32) {
        let ids: Vec<QueueId> =
            self.device(device).map_or_default(|device| device.queues.iter().flatten().copied().collect());
        for id in ids {
            self.kill(id);
        }
        if let Some(device) = self.device_mut(device) {
            device.queues.clear();
        }
    }

    pub fn write_status(&mut self, device: u32, status: u32) -> StatusChange {
        let status = status & STATUS_MASK;
        let Some(slot) = self.device_mut(device) else {
            return StatusChange::NoDevice;
        };
        if status == 0 {
            slot.status = 0;
            slot.features = 0;
            slot.isr = 0;
            self.kill_all(device);
            return StatusChange::Reset;
        }
        let was = slot.status;
        slot.status = status;
        if status & STATUS_DRIVER_OK != 0 && was & STATUS_DRIVER_OK == 0 {
            StatusChange::Ready
        } else {
            StatusChange::Stored
        }
    }

    pub fn broken(&mut self, device: u32) {
        if let Some(slot) = self.device_mut(device) {
            slot.status |= STATUS_NEEDS_RESET;
        }
        self.kill_all(device);
    }

    fn insert(&mut self, queue: Queue) -> Result<QueueId, TransportError> {
        if self.queues.len() >= MAX_TRACKED_QUEUES {
            return Err(TransportError::Exhausted);
        }
        let id = self.next_id();
        self.queues.insert(id, queue);
        Ok(id)
    }

    fn next_id(&mut self) -> QueueId {
        loop {
            self.last_id = if self.last_id >= LAST_ID { FIRST_ID } else { self.last_id + 1 };
            if !self.queues.contains_key(&self.last_id) {
                return self.last_id;
            }
        }
    }

    fn place(&mut self, device: u32, index: usize, id: Option<QueueId>) {
        if let Some(device) = self.device_mut(device) {
            if device.queues.len() <= index {
                device.queues.resize(index + 1, None);
            }
            device.queues[index] = id;
        }
    }

    fn at(&self, device: u32, index: u32) -> Option<QueueId> {
        self.device(device)?.queues.get(slot(index)).copied().flatten()
    }

    pub fn queue_set(
        &mut self,
        memory: &impl Memory,
        device: u32,
        index: u32,
        geometry: Geometry,
        max: Option<u32>,
    ) -> Result<Option<QueueId>, TransportError> {
        let known = max.filter(|_| self.device(device).is_some() && slot(index) < MAX_QUEUES);
        let max = known.ok_or(TransportError::NoQueue)?;
        if let Some(old) = self.at(device, index) {
            self.kill(old);
        }
        if geometry.num == 0 {
            self.place(device, slot(index), None);
            return Ok(None);
        }
        check_geometry(memory.size(), &geometry, max)?;
        let id = self.insert(Queue::new(geometry, 0))?;
        self.place(device, slot(index), Some(id));
        Ok(Some(id))
    }

    pub fn restore_device(&mut self, device: u32, status: u32, features: u64, isr: u32) {
        self.probed = true;
        if self.device(device).is_none() {
            return;
        }
        if let Some(slot) = self.device_mut(device) {
            slot.status = status;
            slot.features = features;
            slot.isr = isr;
            slot.queues.clear();
        }
    }

    pub fn check_restore_device(&self, device: u32, status: u32, isr: u32) -> Result<(), TransportError> {
        self.device(device).ok_or(TransportError::NoDevice)?;
        if status > STATUS_MASK || isr > INTERRUPT_MASK {
            return Err(TransportError::Invalid);
        }
        Ok(())
    }

    pub fn check_restore_queue(
        &self,
        memory: &impl Memory,
        device: u32,
        index: u32,
        geometry: &Geometry,
        max: u32,
    ) -> Result<(), TransportError> {
        if self.device(device).is_none() || slot(index) >= MAX_QUEUES {
            return Err(TransportError::NoQueue);
        }
        check_geometry(memory.size(), geometry, max)
    }

    pub fn restore_queue(
        &mut self,
        memory: &impl Memory,
        device: u32,
        index: u32,
        geometry: Geometry,
        last_avail: u16,
        max: u32,
    ) -> Result<QueueId, TransportError> {
        self.check_restore_queue(memory, device, index, &geometry, max)?;
        let id = self.insert(Queue::new(geometry, last_avail))?;
        self.place(device, slot(index), Some(id));
        Ok(id)
    }

    pub fn notify(&mut self, device: u32, index: u32) -> QueueId {
        self.stats.notifies += 1;
        self.at(device, index).unwrap_or(NO_ID)
    }

    #[must_use]
    pub fn interrupt(&mut self, device: u32) -> u32 {
        self.device_mut(device).map_or(0, |device| std::mem::take(&mut device.isr))
    }

    fn raise_with(&mut self, memory: &mut impl Memory, device: u32, bit: u32) {
        if let Some(slot) = self.device_mut(device) {
            slot.isr |= bit;
            self.stats.interrupts += 1;
            memory.raise();
        }
    }

    pub fn config_changed(&mut self, memory: &mut impl Memory, device: u32) {
        if self.status(device) & STATUS_DRIVER_OK != 0 {
            self.raise_with(memory, device, INTERRUPT_CONFIG);
        }
    }

    pub fn kill(&mut self, id: QueueId) {
        self.set_alive(id, false);
    }

    pub fn set_alive(&mut self, id: QueueId, alive: bool) {
        if let Some(queue) = self.queues.get_mut(&id) {
            queue.set_alive(alive);
        }
    }

    pub fn release(&mut self, id: QueueId) {
        self.queues.remove(&id);
    }

    #[must_use]
    pub fn alive(&self, id: QueueId) -> bool {
        self.queues.get(&id).is_some_and(Queue::alive)
    }

    #[must_use]
    pub fn last_avail(&self, id: QueueId) -> u16 {
        self.queues.get(&id).map_or(0, Queue::last_avail)
    }

    pub fn set_last_avail(&mut self, id: QueueId, value: u16) {
        if let Some(queue) = self.queues.get_mut(&id) {
            queue.set_last_avail(value);
        }
    }

    pub fn pending(&self, memory: &mut impl Memory, id: QueueId) -> Result<u16, GuestFault> {
        self.queues.get(&id).map_or(Ok(0), |queue| queue.pending(memory))
    }

    pub fn no_interrupt(&self, memory: &mut impl Memory, id: QueueId) -> Result<bool, GuestFault> {
        self.queues.get(&id).map_or(Ok(false), |queue| queue.no_interrupt(memory))
    }

    pub fn pop(&mut self, memory: &mut impl Memory, id: QueueId) -> Result<Option<Chain>, PopError> {
        self.queues.get_mut(&id).map_or(Ok(None), |queue| queue.pop(memory))
    }

    pub fn push(
        &mut self,
        memory: &mut impl Memory,
        device: u32,
        id: QueueId,
        head: u32,
        length: u32,
    ) -> Result<(), GuestFault> {
        let Some(queue) = self.queues.get(&id).filter(|queue| queue.alive()) else {
            return Ok(());
        };
        queue.push(memory, head, length)?;
        self.stats.pushes += 1;
        if !queue.no_interrupt(memory)? {
            self.raise_with(memory, device, INTERRUPT_VRING);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guest::fake::FakeMemory;

    const MEMORY_BYTES: usize = 4096;
    const MAX_NUM: u32 = 8;
    const GEOMETRY: Geometry = Geometry { num: 4, desc: 0, avail: 256, used: 512 };
    const NO_INTERRUPT: u16 = 1;
    const FEATURE_DEVICE: u64 = 1 << 3;

    fn ready() -> (Transport, FakeMemory, QueueId) {
        let mut transport = Transport::default();
        transport.add_device();
        let memory = FakeMemory::with_size(MEMORY_BYTES);
        let id = transport.queue_set(&memory, 0, 0, GEOMETRY, Some(MAX_NUM)).unwrap().unwrap();
        (transport, memory, id)
    }

    #[test]
    fn always_offers_version_one() {
        assert_eq!(Transport::offered(FEATURE_DEVICE), FEATURE_DEVICE | VERSION_1);
    }

    #[test]
    fn accepts_only_offered_features_and_remembers_them() {
        let mut transport = Transport::default();
        transport.add_device();
        assert_eq!(transport.set_features(0, FEATURE_DEVICE, VERSION_1 | FEATURE_DEVICE), Ok(()));
        assert_eq!(transport.features(0), VERSION_1 | FEATURE_DEVICE);
        assert_eq!(transport.set_features(0, 0, FEATURE_DEVICE), Err(TransportError::Invalid));
        assert_eq!(transport.features(0), VERSION_1 | FEATURE_DEVICE);
        assert_eq!(transport.set_features(1, 0, 0), Err(TransportError::NoDevice));
    }

    #[test]
    fn announces_ready_once_and_resets_on_zero() {
        let (mut transport, _, id) = ready();
        assert_eq!(transport.write_status(0, 0x103), StatusChange::Stored);
        assert_eq!(transport.write_status(0, 0xf), StatusChange::Ready);
        assert_eq!(transport.write_status(0, 0xf), StatusChange::Stored);
        assert_eq!(transport.write_status(1, 1), StatusChange::NoDevice);
        assert_eq!(transport.write_status(0, 0x100), StatusChange::Reset);
        assert_eq!((transport.status(0), transport.features(0), transport.isr(0)), (0, 0, 0));
        assert!(!transport.alive(id));
        assert_eq!(transport.notify(0, 0), 0);
    }

    #[test]
    fn validates_a_queue_before_creating_it() {
        let (mut transport, memory, old) = ready();
        let set = |transport: &mut Transport, index, geometry, max| {
            transport.queue_set(&memory, 0, index, geometry, max)
        };
        assert_eq!(set(&mut transport, 1, GEOMETRY, None), Err(TransportError::NoQueue));
        assert_eq!(transport.queue_set(&memory, 5, 0, GEOMETRY, Some(MAX_NUM)), Err(TransportError::NoQueue));
        assert!(transport.alive(old));
        assert_eq!(
            set(&mut transport, 0, Geometry { num: 3, ..GEOMETRY }, Some(MAX_NUM)),
            Err(TransportError::Invalid)
        );
        assert!(!transport.alive(old));
        assert_eq!(
            set(&mut transport, 0, Geometry { num: 16, ..GEOMETRY }, Some(MAX_NUM)),
            Err(TransportError::Invalid)
        );
        let far = Geometry { desc: MEMORY_BYTES as u64, ..GEOMETRY };
        assert_eq!(set(&mut transport, 0, far, Some(MAX_NUM)), Err(TransportError::Invalid));
        assert_eq!(set(&mut transport, 0, Geometry { num: 0, ..GEOMETRY }, Some(MAX_NUM)), Ok(None));
        assert_eq!(transport.notify(0, 0), 0);
    }

    #[test]
    fn a_new_queue_replaces_and_kills_the_old_one() {
        let (mut transport, memory, old) = ready();
        let new = transport.queue_set(&memory, 0, 0, GEOMETRY, Some(MAX_NUM)).unwrap().unwrap();
        assert_ne!(new, old);
        assert!(!transport.alive(old) && transport.alive(new));
        assert_eq!(transport.notify(0, 0), new);
        assert_eq!(transport.stats().notifies, 1);
    }

    #[test]
    fn a_push_raises_unless_the_driver_asked_for_silence() {
        let (mut transport, mut memory, id) = ready();
        transport.push(&mut memory, 0, id, 1, 2).unwrap();
        assert_eq!(memory.0.raised, 1);
        assert_eq!((transport.stats().pushes, transport.stats().interrupts), (1, 1));
        assert_eq!(transport.interrupt(0), INTERRUPT_VRING);
        assert_eq!(transport.interrupt(0), 0);
        memory.put_u16(GEOMETRY.avail, NO_INTERRUPT);
        transport.push(&mut memory, 0, id, 1, 2).unwrap();
        assert_eq!(memory.0.raised, 1);
        assert_eq!((transport.stats().pushes, transport.isr(0)), (2, 0));
    }

    #[test]
    fn a_push_on_a_dead_queue_is_dropped() {
        let (mut transport, mut memory, id) = ready();
        transport.kill(id);
        transport.push(&mut memory, 0, id, 1, 2).unwrap();
        assert_eq!(memory.0.raised, 0);
        assert_eq!(transport.stats().pushes, 0);
        assert_eq!(memory.u16_at(GEOMETRY.used + 2), 0);
    }

    #[test]
    fn a_config_change_reaches_only_a_running_driver() {
        let (mut transport, mut memory, _) = ready();
        transport.config_changed(&mut memory, 0);
        assert_eq!(memory.0.raised, 0);
        transport.write_status(0, STATUS_DRIVER_OK);
        transport.config_changed(&mut memory, 0);
        assert_eq!((memory.0.raised, transport.interrupt(0)), (1, INTERRUPT_CONFIG));
    }

    #[test]
    fn a_broken_device_needs_a_reset_and_loses_its_queues() {
        let (mut transport, _, id) = ready();
        transport.write_status(0, 0xf);
        transport.broken(0);
        assert_eq!(transport.status(0), 0xf | STATUS_NEEDS_RESET);
        assert!(!transport.alive(id));
    }

    #[test]
    fn a_restored_device_takes_the_saved_queues_and_leaves_the_replaced_ones_alive() {
        let (mut transport, memory, old) = ready();
        transport.restore_device(0, 0xf, VERSION_1, INTERRUPT_VRING);
        let id = transport.restore_queue(&memory, 0, 1, GEOMETRY, 9, MAX_NUM).unwrap();
        assert!(transport.probed() && transport.alive(old));
        assert_eq!((transport.status(0), transport.features(0), transport.isr(0)), (0xf, VERSION_1, 1));
        assert_eq!(transport.last_avail(id), 9);
        assert_eq!(transport.notify(0, 1), id);
        let missing = transport.restore_queue(&memory, 3, 0, GEOMETRY, 0, MAX_NUM);
        assert_eq!(missing, Err(TransportError::NoQueue));
    }

    #[test]
    fn a_restore_refuses_a_queue_geometry_that_could_hang_or_read_outside_memory() {
        let (mut transport, memory, _) = ready();
        let looping = Geometry { num: u32::MAX, ..GEOMETRY };
        let far = Geometry { used: MEMORY_BYTES as u64, ..GEOMETRY };
        let odd = Geometry { num: 3, ..GEOMETRY };
        let empty = Geometry { num: 0, ..GEOMETRY };
        let past_the_model = Geometry { num: MAX_NUM * 2, ..GEOMETRY };
        for geometry in [looping, far, odd, empty, past_the_model] {
            let restored = transport.restore_queue(&memory, 0, 1, geometry, 0, MAX_NUM);
            assert_eq!(restored, Err(TransportError::Invalid));
            let checked = transport.check_restore_queue(&memory, 0, 1, &geometry, MAX_NUM);
            assert_eq!(checked, Err(TransportError::Invalid));
        }
        assert_eq!(transport.notify(0, 1), 0);
    }

    #[test]
    fn a_restore_check_changes_nothing_and_a_queue_index_past_the_table_is_refused() {
        let (transport, memory, id) = ready();
        assert_eq!(transport.check_restore_queue(&memory, 0, 1, &GEOMETRY, MAX_NUM), Ok(()));
        assert_eq!(
            transport.check_restore_queue(&memory, 0, u32::MAX, &GEOMETRY, MAX_NUM),
            Err(TransportError::NoQueue)
        );
        assert_eq!(
            transport.check_restore_queue(&memory, 4, 0, &GEOMETRY, MAX_NUM),
            Err(TransportError::NoQueue)
        );
        assert!(transport.alive(id));
        assert_eq!(transport.queues.len(), 1);
    }

    #[test]
    fn a_restore_refuses_a_status_or_interrupt_state_no_driver_could_have_left() {
        let (transport, _, _) = ready();
        assert_eq!(transport.check_restore_device(0, 0xff, 3), Ok(()));
        assert_eq!(transport.check_restore_device(0, 0x100, 0), Err(TransportError::Invalid));
        assert_eq!(transport.check_restore_device(0, 0, 4), Err(TransportError::Invalid));
        assert_eq!(transport.check_restore_device(1, 0, 0), Err(TransportError::NoDevice));
    }

    #[test]
    fn queue_ids_wrap_past_what_the_kernel_can_hold_and_skip_those_in_use() {
        let (mut transport, memory, first) = ready();
        transport.last_id = LAST_ID - 1;
        let last = transport.queue_set(&memory, 0, 1, GEOMETRY, Some(MAX_NUM)).unwrap().unwrap();
        assert_eq!(last, LAST_ID);
        let wrapped = transport.queue_set(&memory, 0, 2, GEOMETRY, Some(MAX_NUM)).unwrap().unwrap();
        assert_eq!(wrapped, FIRST_ID + 1);
        assert_ne!(wrapped, first);
        assert_eq!(i32::try_from(last), Ok(i32::MAX));
    }

    #[test]
    fn stops_tracking_queues_nobody_released_after_a_cap_with_enomem() {
        let (mut transport, memory, _) = ready();
        for _ in 0..MAX_TRACKED_QUEUES {
            let _ = transport.queue_set(&memory, 0, 0, GEOMETRY, Some(MAX_NUM));
        }
        assert_eq!(
            transport.queue_set(&memory, 0, 0, GEOMETRY, Some(MAX_NUM)),
            Err(TransportError::Exhausted)
        );
        assert_eq!(TransportError::Exhausted.errno(), ENOMEM);
        transport.release(1);
        assert!(transport.queue_set(&memory, 0, 0, GEOMETRY, Some(MAX_NUM)).is_ok());
    }

    #[test]
    fn a_released_queue_is_forgotten() {
        let (mut transport, mut memory, id) = ready();
        transport.release(id);
        assert!(!transport.alive(id));
        assert_eq!(transport.pending(&mut memory, id), Ok(0));
        assert_eq!(transport.pop(&mut memory, id), Ok(None));
    }
}
