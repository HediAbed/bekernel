use crate::error::WasiError;
use crate::memory::{index, require};
use crate::platform::{Checked, Platform};

const RANDOM_CHUNK_BYTES: u32 = 65536;

pub fn random_get(host: &mut impl Platform, buffer: u32, length: u32) -> Result<(), WasiError> {
    require(host, u64::from(buffer), u64::from(length))?;
    let mut chunk = vec![0; index(length.min(RANDOM_CHUNK_BYTES))];
    let mut offset: u32 = 0;
    while offset < length {
        let size = index((length - offset).min(RANDOM_CHUNK_BYTES));
        host.checked_random_fill(&mut chunk[..size])?;
        host.write_guest(u64::from(buffer) + u64::from(offset), &chunk[..size])?;
        offset += RANDOM_CHUNK_BYTES.min(length - offset);
    }
    Ok(())
}
