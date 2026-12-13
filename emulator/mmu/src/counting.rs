pub const COUNTING: bool = cfg!(feature = "jit-counters");

#[inline]
pub const fn count(slot: &mut u64, amount: u64) {
    if COUNTING {
        *slot = slot.wrapping_add(amount);
    }
}
