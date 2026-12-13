use crate::guest::contains;

pub const MAX_ACCESS_BYTES: u32 = 1 << 12;

#[must_use]
pub fn access_fits(memory_size: u64, buffer: u64, length: u32) -> bool {
    length <= MAX_ACCESS_BYTES && contains(memory_size, buffer, u64::from(length))
}

#[must_use]
pub fn start(offset: u32, config_length: u32) -> u32 {
    offset.min(config_length)
}

#[must_use]
pub fn end(offset: u32, length: u32, config_length: u32) -> u32 {
    u32::try_from(u64::from(offset) + u64::from(length)).unwrap_or(u32::MAX).min(config_length)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MEMORY: u64 = 4096;

    #[test]
    fn takes_an_access_that_ends_on_the_last_byte_of_memory() {
        assert!(access_fits(MEMORY, MEMORY - 8, 8));
        assert!(access_fits(MEMORY, MEMORY, 0));
        assert!(access_fits(MEMORY, 0, 0));
    }

    #[test]
    fn refuses_an_access_that_leaves_memory_or_starts_before_it() {
        assert!(!access_fits(MEMORY, MEMORY - 7, 8));
        assert!(!access_fits(MEMORY, MEMORY + 1, 0));
        assert!(!access_fits(MEMORY, u64::MAX, 1));
        assert!(!access_fits(MEMORY, u64::MAX, 0));
    }

    #[test]
    fn refuses_a_length_no_config_space_has_even_inside_a_huge_memory() {
        assert!(access_fits(u64::MAX, 0, MAX_ACCESS_BYTES));
        assert!(!access_fits(u64::MAX, 0, MAX_ACCESS_BYTES + 1));
        assert!(!access_fits(u64::MAX, 0, u32::MAX));
    }

    #[test]
    fn clamps_the_window_to_the_config_space() {
        assert_eq!((start(4, 12), end(4, 4, 12)), (4, 8));
        assert_eq!((start(8, 12), end(8, 16, 12)), (8, 12));
        assert_eq!((start(20, 12), end(20, 4, 12)), (12, 12));
        assert_eq!(end(u32::MAX, u32::MAX, 12), 12);
    }
}
