use device_kit::Host;

use crate::error::WasiError;
use crate::memory::{self, le_u32};

const IOVEC_BYTES: usize = 8;
const IOVEC_SPAN: u64 = IOVEC_BYTES as u64;
const LENGTH_OFFSET: usize = 4;
pub const MAX_IOVECS: u32 = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Iovec {
    pub address: u32,
    pub length: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    Continue,
    Stop,
}

fn snapshot(host: &mut impl Host, table: u32, count: u32) -> Result<Vec<u8>, WasiError> {
    if count > MAX_IOVECS {
        return Err(WasiError::InvalidArgument);
    }
    memory::read_exact(host, u64::from(table), u64::from(count) * IOVEC_SPAN)
}

pub fn walk<H: Host>(
    host: &mut H,
    table: u32,
    count: u32,
    mut visit: impl FnMut(&mut H, Iovec) -> Result<Flow, WasiError>,
) -> Result<(), WasiError> {
    let bytes = snapshot(host, table, count)?;
    let (entries, _) = bytes.as_chunks::<IOVEC_BYTES>();
    for entry in entries {
        let iovec = Iovec { address: le_u32(entry, 0), length: le_u32(entry, LENGTH_OFFSET) };
        if visit(host, iovec)? == Flow::Stop {
            break;
        }
    }
    Ok(())
}
