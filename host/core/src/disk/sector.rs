pub const SECTOR_BYTES: u64 = 512;

#[must_use]
pub const fn whole_sectors(bytes: u64) -> u64 {
    bytes / SECTOR_BYTES * SECTOR_BYTES
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_down_to_whole_sectors() {
        assert_eq!(whole_sectors(1500), 1024);
        assert_eq!(whole_sectors(511), 0);
        assert_eq!(whole_sectors(1024), 1024);
    }
}
