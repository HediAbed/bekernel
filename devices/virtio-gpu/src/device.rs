use std::collections::HashMap;

use crate::backing::Backing;
use crate::effect::{Effect, Mode};
use crate::flow::Flow;
use crate::formats::Formats;
use crate::resource::Resource;
use crate::size::Size;
use crate::step::{Completion, Disposition, Progress, Step};
use crate::wire::{self, EVENT_DISPLAY, HEADER_BYTES, Rect, ResponseType};

const FEATURE_EDID: u64 = 1 << 1;
const EVENTS_CLEAR_AT: f64 = 4.0;
const EVENTS_CLEAR_BYTES: usize = 4;
const RESOURCES_BLOCKER: &str = "virtio-gpu resources";
const COMMANDS_BLOCKER: &str = "virtio-gpu commands";
const BLOCKER_SEPARATOR: &str = ", ";
const BLOCKER_PARTS: usize = 2;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    pub commands: u64,
    pub errors: u64,
    pub transfers: u64,
    pub transfer_bytes: u64,
    pub flushes: u64,
    pub cursor: u64,
    pub backend: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scanout {
    pub resource: u32,
    pub rect: Rect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackendScanout {
    pub id: u32,
    pub rect: Rect,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BackendAnswer {
    Unknown,
    Found { width: f64, height: f64 },
}

#[derive(Debug, Clone, Default)]
pub struct Answers {
    pub size: Option<(Size, Vec<u8>)>,
    pub backend_resource: Option<BackendAnswer>,
}

#[derive(Debug, Clone, Copy)]
pub struct Environment {
    pub memory_size: u64,
    pub capset_count: f64,
}

#[derive(Debug, Clone, Default)]
pub struct Gpu {
    pub(crate) formats: Formats,
    pub(crate) has_backend: bool,
    pub(crate) resources: HashMap<u32, Resource>,
    pub(crate) scanout: Option<Scanout>,
    pub(crate) backend_scanout: Option<BackendScanout>,
    pub(crate) told: Option<Size>,
    pub(crate) stats: Stats,
    pub(crate) fenced: bool,
    pub(crate) suspended: Option<Vec<u8>>,
    pub(crate) answers: Answers,
    pub(crate) host_bytes: u64,
    pub(crate) backing_entries: usize,
    pub flow: Flow,
    events_read: u32,
}

fn joined(parts: [&str; BLOCKER_PARTS]) -> String {
    parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(BLOCKER_SEPARATOR)
}

impl Gpu {
    #[must_use]
    pub fn new(formats: Formats, has_backend: bool) -> Self {
        Self { formats, has_backend, ..Self::default() }
    }

    #[must_use]
    pub fn features(backend: u64) -> u64 {
        FEATURE_EDID | backend
    }

    #[must_use]
    pub fn config(&self, capset_count: u32) -> Vec<u8> {
        wire::config(self.events_read, capset_count)
    }

    pub fn config_write(&mut self, offset: f64, data: &[u8]) {
        if offset == EVENTS_CLEAR_AT
            && let Some(clear) = data.get(..EVENTS_CLEAR_BYTES).and_then(|bytes| bytes.try_into().ok())
        {
            self.events_read &= !u32::from_le_bytes(clear);
        }
    }

    pub fn display_changed(&mut self, size: Size, force: bool) -> bool {
        let unchanged = self.told.is_none_or(|told| told == size);
        if !force && unchanged {
            return false;
        }
        self.events_read |= EVENT_DISPLAY;
        true
    }

    #[must_use]
    pub fn told(&self) -> Option<Size> {
        self.told
    }

    pub fn reset(&mut self) -> Vec<Effect> {
        let mut effects = Vec::new();
        self.flow.reset();
        self.resources.clear();
        self.host_bytes = 0;
        self.backing_entries = 0;
        self.set_scanout(None, &mut effects);
        self.backend_scanout = None;
        self.events_read = 0;
        effects
    }

    #[must_use]
    pub fn held(&self, backend: &str) -> String {
        if self.resources.is_empty() || backend.contains(RESOURCES_BLOCKER) {
            backend.to_owned()
        } else {
            joined([RESOURCES_BLOCKER, backend])
        }
    }

    #[must_use]
    pub fn blocker(&self, backend: &str) -> String {
        let commands = if self.flow.pending() > 0 { COMMANDS_BLOCKER } else { "" };
        joined([commands, &self.held(backend)])
    }

    #[must_use]
    pub fn resource_count(&self) -> usize {
        self.resources.len()
    }

    #[must_use]
    pub const fn host_bytes(&self) -> u64 {
        self.host_bytes
    }

    #[must_use]
    pub const fn backing_entries(&self) -> usize {
        self.backing_entries
    }

    #[must_use]
    pub fn host_view(&self, resource: u32) -> Option<&[u8]> {
        self.resources.get(&resource)?.host.as_deref()
    }

    pub fn forget(&mut self, resource: u32) {
        if let Some(gone) = self.resources.remove(&resource) {
            self.host_bytes = self.host_bytes.saturating_sub(gone.host_bytes());
            self.backing_entries = self.backing_entries.saturating_sub(gone.backing_entries());
        }
    }

    #[must_use]
    pub fn scanout_mode(&self) -> Option<Mode> {
        if let Some(shown) = self.backend_scanout {
            return Some(Mode::backend(shown.rect));
        }
        let shown = self.scanout?;
        let resource = self.resources.get(&shown.resource)?;
        Some(Mode {
            width: shown.rect.width,
            height: shown.rect.height,
            stride: u64::from(resource.width) * wire::BYTES_PER_PIXEL,
        })
    }

    #[must_use]
    pub fn backing_of(&self, resource: u32) -> Option<&Backing> {
        self.resources.get(&resource)?.backing.as_ref()
    }

    #[must_use]
    pub const fn stats(&self) -> Stats {
        self.stats
    }

    pub fn cursor_taken(&mut self) {
        self.stats.cursor += 1;
    }

    pub fn supply_size(&mut self, size: Size, edid: Vec<u8>) {
        self.answers.size = Some((size, edid));
    }

    pub fn supply_backend_resource(&mut self, answer: BackendAnswer) {
        self.answers.backend_resource = Some(answer);
    }

    pub fn fail(&mut self) -> Vec<u8> {
        self.suspended = None;
        self.answers = Answers::default();
        self.stats.errors += 1;
        Self::unspecified()
    }

    #[must_use]
    pub fn unspecified() -> Vec<u8> {
        wire::response(ResponseType::Unspecified, HEADER_BYTES)
    }

    #[must_use]
    pub fn failed_step(&mut self) -> Step {
        let response = self.fail();
        Step {
            fenced: self.fenced,
            progress: Progress::Done(Completion {
                effects: Vec::new(),
                disposition: Disposition::Respond(response),
            }),
        }
    }
}
