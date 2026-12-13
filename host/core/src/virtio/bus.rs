use std::fmt::{Debug, Formatter};

use device_virtio::{
    Buffer, Chain, Geometry, Memory, PopError, QueueId, StatusChange, Transport, codes, config,
};

use crate::display::{DisplayModel, DisplaySize};

const NO_DEVICE_ID: i32 = 0;
const NO_FEATURES: i64 = 0;
const NO_QUEUE: QueueId = 0;

pub type LogLine = Box<dyn Fn(&str)>;

pub struct QueueAccess<'a, M> {
    transport: &'a mut Transport,
    memory: &'a mut M,
    device: u32,
    id: QueueId,
}

impl<M> Debug for QueueAccess<'_, M> {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("QueueAccess").field("device", &self.device).field("id", &self.id).finish()
    }
}

impl<M: Memory> QueueAccess<'_, M> {
    pub fn pop(&mut self) -> Result<Option<Chain>, PopError> {
        self.transport.pop(self.memory, self.id)
    }

    pub fn push(&mut self, chain: &Chain, length: u32) -> Result<(), String> {
        self.transport
            .push(self.memory, self.device, self.id, u32::from(chain.head), length)
            .map_err(|error| error.to_string())
    }

    pub fn read(&mut self, chain: &Chain, limit: usize) -> Result<Vec<u8>, String> {
        let mut bytes = Vec::new();
        for Buffer { address, length } in &chain.readable {
            let at = bytes.len();
            let take = usize::try_from(*length).unwrap_or(usize::MAX).min(limit.saturating_sub(at));
            bytes.resize(at + take, 0);
            self.memory.read_guest(*address, &mut bytes[at..]).map_err(|error| error.to_string())?;
        }
        Ok(bytes)
    }

    pub fn write(&mut self, chain: &Chain, data: &[u8]) -> Result<u32, String> {
        let mut offset = 0;
        for Buffer { address, length } in &chain.writable {
            if offset >= data.len() {
                break;
            }
            let take = usize::try_from(*length).unwrap_or(usize::MAX).min(data.len() - offset);
            self.memory
                .write_guest(*address, &data[offset..offset + take])
                .map_err(|error| error.to_string())?;
            offset += take;
        }
        Ok(u32::try_from(offset).unwrap_or(u32::MAX))
    }

    pub fn memory(&mut self) -> &mut M {
        self.memory
    }
}

pub trait VirtioModel<M: Memory> {
    fn display(&self) -> Option<&dyn DisplayModel> {
        None
    }
    fn display_mut(&mut self) -> Option<&mut dyn DisplayModel> {
        None
    }
    fn device_id(&self) -> u32;
    fn queue_sizes(&self) -> &[u32];
    fn features(&self) -> u64;
    fn config(&self) -> Vec<u8>;
    fn config_write(&mut self, offset: u32, data: &[u8]);
    fn reset(&mut self);
    fn notify(&mut self, queue: usize, access: &mut QueueAccess<'_, M>) -> Result<(), String>;
}

pub struct VirtioBus<M> {
    transport: Transport,
    models: Vec<Box<dyn VirtioModel<M>>>,
    memory: M,
    log: LogLine,
}

impl<M> Debug for VirtioBus<M> {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("VirtioBus")
    }
}

fn slot(device: i32) -> usize {
    usize::try_from(device.cast_unsigned()).unwrap_or(usize::MAX)
}

impl<M: Memory> VirtioBus<M> {
    #[must_use]
    pub fn new(memory: M, log: LogLine) -> Self {
        Self { transport: Transport::default(), models: Vec::new(), memory, log }
    }

    pub fn add(&mut self, model: Box<dyn VirtioModel<M>>) {
        self.models.push(model);
        self.transport.add_device();
    }

    pub fn init(&mut self, index: i32) -> i32 {
        self.transport.probe();
        self.models
            .get(slot(index))
            .map_or(NO_DEVICE_ID, |model| i32::try_from(model.device_id()).unwrap_or_default())
    }

    #[must_use]
    pub fn features(&self, device: i32) -> i64 {
        self.models
            .get(slot(device))
            .map_or(NO_FEATURES, |model| Transport::offered(model.features()).cast_signed())
    }

    pub fn set_features(&mut self, device: i32, features: i64) -> i32 {
        let offered = self.models.get(slot(device)).map_or(0, |model| model.features());
        codes::unit_result(self.transport.set_features(
            device.cast_unsigned(),
            offered,
            features.cast_unsigned(),
        ))
    }

    pub fn config(&mut self, device: i32, offset: i32, buffer: i64, length: i32, write: i32) {
        let Some(model) = self.models.get_mut(slot(device)) else { return };
        let (buffer, length, offset) =
            (buffer.cast_unsigned(), length.cast_unsigned(), offset.cast_unsigned());
        if !config::access_fits(self.memory.size(), buffer, length) {
            return;
        }
        let size = usize::try_from(length).unwrap_or(0);
        if write != 0 {
            let mut data = vec![0; size];
            if self.memory.read_guest(buffer, &mut data).is_ok() {
                model.config_write(offset, &data);
            }
            return;
        }
        let space = model.config();
        let space_length = u32::try_from(space.len()).unwrap_or(u32::MAX);
        let from = usize::try_from(config::start(offset, space_length)).unwrap_or(0);
        let to = usize::try_from(config::end(offset, length, space_length)).unwrap_or(0);
        let mut window = space[from..to].to_vec();
        window.resize(size, 0);
        let _ = self.memory.write_guest(buffer, &window);
    }

    pub fn status(&mut self, device: i32, status: i32) {
        let change = self.transport.write_status(device.cast_unsigned(), status.cast_unsigned());
        if change == StatusChange::Reset
            && let Some(model) = self.models.get_mut(slot(device))
        {
            model.reset();
        }
    }

    #[must_use]
    pub fn queue_max(&self, device: i32, index: i32) -> i32 {
        self.models
            .get(slot(device))
            .and_then(|model| model.queue_sizes().get(slot(index)))
            .map_or(0, |size| i32::try_from(*size).unwrap_or_default())
    }

    pub fn queue_set(&mut self, device: i32, index: i32, num: i32, desc: i64, avail: i64, used: i64) -> i32 {
        let geometry = Geometry {
            num: num.cast_unsigned(),
            desc: desc.cast_unsigned(),
            avail: avail.cast_unsigned(),
            used: used.cast_unsigned(),
        };
        let max =
            self.models.get(slot(device)).and_then(|model| model.queue_sizes().get(slot(index)).copied());
        codes::queue_result(self.transport.queue_set(
            &self.memory,
            device.cast_unsigned(),
            index.cast_unsigned(),
            geometry,
            max,
        ))
    }

    pub fn notify(&mut self, device: i32, index: i32) {
        let id = self.transport.notify(device.cast_unsigned(), index.cast_unsigned());
        if id == NO_QUEUE {
            return;
        }
        let Some(model) = self.models.get_mut(slot(device)) else { return };
        let mut access = QueueAccess {
            transport: &mut self.transport,
            memory: &mut self.memory,
            device: device.cast_unsigned(),
            id,
        };
        if let Err(message) = model.notify(slot(index), &mut access) {
            (self.log)(&format!("[virtio] device {}: {message}; the device stops", model.device_id()));
            self.transport.broken(device.cast_unsigned());
        }
    }

    pub fn interrupt(&mut self, device: i32) -> i32 {
        i32::try_from(self.transport.interrupt(device.cast_unsigned())).unwrap_or_default()
    }

    #[must_use]
    pub fn display(&self) -> Option<&dyn DisplayModel> {
        self.models.iter().find_map(|model| model.display())
    }

    fn display_device(&mut self) -> Option<(usize, &mut dyn DisplayModel)> {
        self.models.iter_mut().enumerate().find_map(|(device, model)| Some((device, model.display_mut()?)))
    }

    pub fn set_display_dpi(&mut self, dpi: Option<f64>) {
        if let Some((_, display)) = self.display_device() {
            display.set_dpi(dpi);
        }
    }

    pub fn set_display_size(&mut self, size: DisplaySize) {
        if let Some((_, display)) = self.display_device() {
            display.set_size(size);
        }
    }

    pub fn resize_display(&mut self, size: DisplaySize) {
        let Some((device, display)) = self.display_device() else { return };
        if display.resize(size) {
            self.transport.config_changed(&mut self.memory, u32::try_from(device).unwrap_or(u32::MAX));
        }
    }
}

#[cfg(test)]
mod tests;
