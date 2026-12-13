use std::cell::RefCell;
use std::rc::Rc;

use device_kit::Host;

use crate::arguments::Arguments;
use crate::catalog::Catalog;
use crate::descriptors::{Descriptor, Descriptors};
use crate::error::WasiError;
use crate::poll::PendingPoll;
use crate::setup::{self, SetupError};

#[derive(Debug, Default)]
pub struct Wasi {
    pub(crate) arguments: Arguments,
    pub(crate) catalog: Catalog,
    pub(crate) descriptors: RefCell<Descriptors>,
    pub(crate) pending_poll: RefCell<Option<Rc<PendingPoll>>>,
}

impl Wasi {
    pub fn from_setup(bytes: &[u8]) -> Result<Self, SetupError> {
        let (arguments, catalog) = setup::decode(bytes)?;
        Ok(Self { arguments, catalog, ..Self::default() })
    }

    pub(crate) fn descriptor(&self, number: u32) -> Option<Descriptor> {
        self.descriptors.borrow().get(number)
    }

    pub fn args_sizes_get(&self, host: &mut impl Host, count_at: u32, size_at: u32) -> Result<(), WasiError> {
        Ok(self.arguments.write_sizes(host, count_at, size_at)?)
    }

    pub fn args_get(&self, host: &mut impl Host, table: u32, block: u32) -> Result<(), WasiError> {
        Ok(self.arguments.write_into(host, table, block)?)
    }

    #[must_use]
    pub fn describe_descriptors(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        for (number, descriptor) in self.descriptors.borrow().entries() {
            let (index, position) = match descriptor {
                Descriptor::File(file) => (file.index, file.position),
                _ => (0, 0),
            };
            bytes.extend_from_slice(&number.to_le_bytes());
            bytes.extend_from_slice(&(descriptor.kind() as u32).to_le_bytes());
            bytes.extend_from_slice(&index.to_le_bytes());
            bytes.extend_from_slice(&position.to_le_bytes());
        }
        bytes
    }
}
