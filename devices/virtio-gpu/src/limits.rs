use crate::wire::{BACKING_ENTRY_BYTES, BACKING_HEADER_BYTES, BYTES_PER_PIXEL};

pub const MAX_RESOURCE_DIMENSION: u32 = 16384;
pub const MAX_RESOURCES: usize = 1 << 16;
pub const MAX_BACKING_ENTRIES: usize = 1 << 18;
const BACKED_RESOURCES_AT_ONCE: usize = 4;
pub const MAX_TOTAL_BACKING_ENTRIES: usize = BACKED_RESOURCES_AT_ONCE * MAX_BACKING_ENTRIES;
pub const MAX_MODE_SIDE: u64 = 4095;
const RESIDENT_HOST_COPIES: u64 = 2;
pub const MAX_HOST_BYTES: u64 = RESIDENT_HOST_COPIES * MAX_MODE_SIDE * MAX_MODE_SIDE * BYTES_PER_PIXEL;

#[must_use]
pub fn max_request_bytes() -> usize {
    let entry_bytes = usize::try_from(BACKING_ENTRY_BYTES).unwrap_or(usize::MAX);
    BACKING_HEADER_BYTES.saturating_add(MAX_BACKING_ENTRIES.saturating_mul(entry_bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE_BYTES: u64 = 4096;

    #[test]
    fn a_resource_never_needs_more_entries_than_it_has_pages() {
        let side = u64::from(MAX_RESOURCE_DIMENSION);
        let pages = side * side * BYTES_PER_PIXEL / PAGE_BYTES;
        assert_eq!(u64::try_from(MAX_BACKING_ENTRIES), Ok(pages));
    }

    #[test]
    fn the_request_limit_holds_the_largest_backing_and_nothing_else_needs_more() {
        let largest = BACKING_HEADER_BYTES + MAX_BACKING_ENTRIES * 16;
        assert_eq!(max_request_bytes(), largest);
        assert!(max_request_bytes() > crate::wire::HEADER_BYTES + 32);
    }

    #[test]
    fn two_resident_host_copies_fit_the_largest_mode_the_device_offers() {
        let one_mode = MAX_MODE_SIDE * MAX_MODE_SIDE * BYTES_PER_PIXEL;
        assert_eq!(MAX_HOST_BYTES, 2 * one_mode);
    }
}
