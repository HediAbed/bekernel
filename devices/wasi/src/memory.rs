use device_kit::{GuestFault, Host};

use crate::error::WasiError;

pub const U32_BYTES: usize = 4;
pub const U64_BYTES: usize = 8;

#[must_use]
pub fn index(value: u32) -> usize {
    usize::try_from(value).unwrap_or(usize::MAX)
}

pub fn require(host: &mut impl Host, address: u64, length: u64) -> Result<(), GuestFault> {
    let Some(last) = length.checked_sub(1) else {
        return Ok(());
    };
    let fault = GuestFault { address, length: usize::try_from(length).unwrap_or(usize::MAX) };
    let end = address.checked_add(last).ok_or(fault)?;
    host.read_guest(end, &mut [0; 1]).map_err(|_| fault)
}

pub fn zeroed(length: usize) -> Result<Vec<u8>, WasiError> {
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(length).map_err(|_| WasiError::NoMemory)?;
    bytes.resize(length, 0);
    Ok(bytes)
}

pub fn read_exact(host: &mut impl Host, address: u64, length: u64) -> Result<Vec<u8>, WasiError> {
    if length == 0 {
        return Ok(Vec::new());
    }
    require(host, address, length)?;
    let mut bytes = zeroed(usize::try_from(length).map_err(|_| WasiError::NoMemory)?)?;
    host.read_guest(address, &mut bytes)?;
    Ok(bytes)
}

#[must_use]
pub fn signed(value: u32) -> i64 {
    i64::from(i32::from_le_bytes(value.to_le_bytes()))
}

fn clamped_index(index: i64, size: u64) -> u64 {
    let size = i64::try_from(size).unwrap_or(i64::MAX);
    let clamped = if index < 0 { size.saturating_add(index).max(0) } else { index.min(size) };
    u64::try_from(clamped).unwrap_or(0)
}

#[must_use]
pub fn slice_of(start: u32, length: u32, size: u64) -> (u64, u64) {
    let from = signed(start);
    let first = clamped_index(from, size);
    let last = clamped_index(from + signed(length), size);
    (first, last.saturating_sub(first))
}

fn array<const N: usize>(bytes: &[u8], offset: usize) -> [u8; N] {
    let mut word = [0; N];
    word.copy_from_slice(&bytes[offset..offset + N]);
    word
}

#[must_use]
pub fn le_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(array(bytes, offset))
}

#[must_use]
pub fn le_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(array(bytes, offset))
}

#[must_use]
pub fn le_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(array(bytes, offset))
}

pub fn put(buffer: &mut [u8], offset: usize, value: &[u8]) {
    buffer[offset..offset + value.len()].copy_from_slice(value);
}
