#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the range of {length} bytes at {address:#x} is outside the guest memory")]
pub struct GuestFault {
    pub address: u64,
    pub length: usize,
}

pub fn guest_offset(address: u64, length: usize, size: u64) -> Result<usize, GuestFault> {
    let fault = GuestFault { address, length };
    let end = u64::try_from(length).ok().and_then(|length| address.checked_add(length));
    if end.is_none_or(|end| end > size) {
        return Err(fault);
    }
    usize::try_from(address).map_err(|_| fault)
}

pub trait Host {
    fn write_guest(&mut self, address: u64, bytes: &[u8]) -> Result<(), GuestFault>;
    fn read_guest(&mut self, address: u64, target: &mut [u8]) -> Result<(), GuestFault>;
    fn raise(&mut self);
    fn import_failed(&mut self) -> bool;
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: u64 = 16;
    const FOUR_GIB: u64 = 1 << 32;

    #[test]
    fn names_where_a_guest_access_starts() {
        assert_eq!(guest_offset(4, 3, SIZE), Ok(4));
        assert_eq!(guest_offset(SIZE, 0, SIZE), Ok(16));
        assert_eq!(guest_offset(SIZE - 3, 3, SIZE), Ok(13));
    }

    #[test]
    fn faults_on_a_range_that_ends_past_the_memory_or_wraps() {
        let fault = |address, length| Err(GuestFault { address, length });
        assert_eq!(guest_offset(14, 3, SIZE), fault(14, 3));
        assert_eq!(guest_offset(u64::MAX, 1, SIZE), fault(u64::MAX, 1));
        assert_eq!(guest_offset(1, usize::MAX, SIZE), fault(1, usize::MAX));
    }

    #[test]
    fn a_memory_of_four_gibibytes_is_addressed_to_its_last_byte() {
        let last = FOUR_GIB - 16;
        assert_eq!(guest_offset(last, 16, FOUR_GIB), Ok(usize::try_from(last).unwrap()));
        assert!(guest_offset(last + 1, 16, FOUR_GIB).is_err());
    }
}
