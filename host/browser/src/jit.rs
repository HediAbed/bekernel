use std::cell::Cell;
use std::rc::Rc;

use host_core::{Install, InstallError, JitEngine};

use crate::abi::{self, BlockInstall, BlockRequest};
use crate::{BrowserPlatform, Handle};

#[derive(Debug)]
pub struct BrowserJit {
    platform: Rc<BrowserPlatform>,
    table: Cell<Option<Handle>>,
    shared: Cell<bool>,
    log: fn(&str),
}

impl BrowserJit {
    #[must_use]
    pub fn new(platform: Rc<BrowserPlatform>, log: fn(&str)) -> Self {
        Self { platform, table: Cell::new(None), shared: Cell::new(false), log }
    }

    pub fn attach(&self, table: Option<Handle>, shared: bool) {
        self.table.set(table);
        self.shared.set(shared);
    }

    fn failure(error: Handle) -> InstallError {
        let message = abi::error_message_of(error);
        abi::release(error);
        InstallError::Engine(message)
    }
}

impl JitEngine for BrowserJit {
    type Saved = Option<Handle>;

    fn has_table(&self) -> bool {
        self.table.get().is_some()
    }

    fn memory_bytes(&self) -> u64 {
        host_core::Guest::size(&*self.platform)
    }

    fn is_shared(&self) -> bool {
        self.shared.get()
    }

    fn simd_supported(&self) -> bool {
        abi::has_simd()
    }

    fn tail_calls_supported(&self) -> bool {
        abi::has_tail_calls()
    }

    fn now_ms(&self) -> f64 {
        abi::monotonic()
    }

    fn log(&self, line: &str) {
        (self.log)(line);
    }

    fn install(&self, request: Install) -> Result<Option<Self::Saved>, InstallError> {
        let table = self.table.get().ok_or_else(|| InstallError::Engine("JIT not enabled".to_owned()))?;
        let narrow = |value: u64| {
            u32::try_from(value).map_err(|_| InstallError::Engine("bad module range".to_owned()))
        };
        let installed = abi::install_block(BlockRequest {
            table,
            memory: self.platform.guest_memory(),
            pointer: narrow(request.pointer)?,
            length: narrow(request.length)?,
            slot: request.slot,
            warm: request.warm,
            replaces: request.replaces,
        });
        match installed {
            BlockInstall::Saved(saved) => Ok((!request.replaces).then_some(saved)),
            BlockInstall::BadSlot => Err(InstallError::BadSlot(request.slot)),
            BlockInstall::Failed(error) => Err(Self::failure(error)),
        }
    }

    fn restore(&self, slot: u32, saved: Self::Saved) {
        if let Some(table) = self.table.get() {
            abi::restore_block(table, slot, saved);
        }
    }

    fn pressure(&self, bytes: f64) -> bool {
        abi::pressure_with(bytes)
    }
}
