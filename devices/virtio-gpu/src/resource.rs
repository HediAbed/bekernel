use crate::backing::Backing;
use crate::formats::ByteOrder;

#[derive(Debug, Clone)]
pub struct Resource {
    pub order: ByteOrder,
    pub width: u32,
    pub height: u32,
    pub backing: Option<Backing>,
    pub host: Option<Vec<u8>>,
    pub hosted: bool,
}

impl Resource {
    #[must_use]
    pub fn backing_entries(&self) -> usize {
        self.backing.as_ref().map_or(0, |backing| backing.entries().len())
    }

    #[must_use]
    pub fn host_bytes(&self) -> u64 {
        self.host.as_ref().map_or(0, |image| u64::try_from(image.len()).unwrap_or(u64::MAX))
    }
}
