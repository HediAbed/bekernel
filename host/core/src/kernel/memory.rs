pub const MIB: u64 = 1_048_576;
pub const PAGE_BYTES: u64 = 65_536;
const INITRD_MIN_HEADROOM_MIB: u64 = 40;
const KERNEL_HEADROOM_MIB: u64 = 32;
const INITRD_ALIGNMENT: u64 = 4096;
const FAILURE_SEPARATOR: &str = "; ";

#[must_use]
pub fn sizes(requested: u32, fallbacks: &[u32]) -> Vec<u32> {
    let smaller = fallbacks.iter().copied().filter(|size| *size < requested);
    std::iter::once(requested).chain(smaller).collect()
}

#[must_use]
pub fn pages(mib: u32) -> u32 {
    let bytes = u64::from(mib) * MIB;
    u32::try_from(bytes.div_ceil(PAGE_BYTES)).unwrap_or(u32::MAX)
}

#[must_use]
pub fn gives_up_after(mib: u32, initrd_bytes: u64) -> bool {
    initrd_bytes != 0 && u64::from(mib) * MIB < initrd_bytes + INITRD_MIN_HEADROOM_MIB * MIB
}

#[must_use]
pub fn recovered_line(mib: u32, failures: &[String]) -> Option<String> {
    (!failures.is_empty())
        .then(|| format!("[host] allocated {mib} MiB after failing: {}", failures.join(FAILURE_SEPARATOR)))
}

#[must_use]
pub fn exhausted_text(failures: &[String]) -> String {
    format!("cannot allocate the kernel memory (WebAssembly.Memory): {}", failures.join(FAILURE_SEPARATOR))
}

#[must_use]
pub fn failure_text(mib: u32, message: &str) -> String {
    format!("{mib} MiB: {message}")
}

#[allow(clippy::cast_precision_loss)]
pub fn initrd_room(total: u64, initrd_bytes: u64, kernel_end: u64) -> Result<(), String> {
    if initrd_bytes == 0 {
        return Ok(());
    }
    let start = total.saturating_sub(initrd_bytes) / INITRD_ALIGNMENT * INITRD_ALIGNMENT;
    let floor = kernel_end + KERNEL_HEADROOM_MIB * MIB;
    if total >= initrd_bytes && start >= floor {
        return Ok(());
    }
    let needed = (floor + initrd_bytes).div_ceil(MIB) + 1;
    Err(format!(
        "not enough memory for the {:.1} MiB initrd ({} MiB available, {needed} MiB required)",
        initrd_bytes as f64 / MIB as f64,
        total / MIB,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_requested_size_comes_first_and_only_smaller_fallbacks_follow() {
        assert_eq!(sizes(256, &[512, 128, 256, 64]), [256, 128, 64]);
        assert_eq!(sizes(256, &[]), [256]);
    }

    #[test]
    fn a_size_in_mebibytes_rounds_up_to_whole_pages() {
        assert_eq!(pages(1), 16);
        assert_eq!(pages(256), 4096);
    }

    #[test]
    fn a_failed_size_ends_the_search_only_when_the_initrd_could_not_fit_with_its_headroom() {
        let initrd = 10 * MIB;
        assert!(gives_up_after(49, initrd));
        assert!(!gives_up_after(50, initrd));
        assert!(!gives_up_after(1, 0));
    }

    #[test]
    fn the_failures_are_listed_in_the_order_they_happened() {
        let failures = [failure_text(256, "no"), failure_text(128, "still no")];
        assert_eq!(
            recovered_line(64, &failures).unwrap(),
            "[host] allocated 64 MiB after failing: 256 MiB: no; 128 MiB: still no"
        );
        assert_eq!(recovered_line(256, &[]), None);
        assert_eq!(
            exhausted_text(&failures),
            "cannot allocate the kernel memory (WebAssembly.Memory): 256 MiB: no; 128 MiB: still no"
        );
    }

    #[test]
    fn the_initrd_must_leave_the_kernel_its_headroom_below_it() {
        let total = 256 * MIB;
        let initrd = 100 * MIB;
        assert_eq!(initrd_room(total, initrd, 100 * MIB), Ok(()));
        let error = initrd_room(total, initrd, 140 * MIB).unwrap_err();
        assert_eq!(error, "not enough memory for the 100.0 MiB initrd (256 MiB available, 273 MiB required)");
        assert_eq!(initrd_room(total, 0, total), Ok(()));
        assert!(initrd_room(MIB, 2 * MIB, 0).is_err());
    }
}
