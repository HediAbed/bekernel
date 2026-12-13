#![expect(clippy::inline_always)]

use kwemu_state::layout::values;

use crate::types::{DTLB_ENTRIES, MemFront, Tlb};

const DTLB_INDEX_MASK: u64 = (DTLB_ENTRIES - 1) as u64;

#[inline]
pub(crate) const fn dtlb_index(va: u64) -> usize {
    ((va >> values::PAGE_SHIFT) & DTLB_INDEX_MASK) as usize
}

#[inline(always)]
const fn hit_bytes(entry: &Tlb, va: u64, len: u64) -> Option<u64> {
    if entry.tag == va.wrapping_add(len - 1) >> values::PAGE_SHIFT {
        Some(va.wrapping_add(entry.add))
    } else {
        None
    }
}

#[inline]
const fn hit<const LEN: u64>(entry: &Tlb, va: u64) -> Option<u64> {
    hit_bytes(entry, va, LEN)
}

impl MemFront {
    #[inline]
    #[must_use]
    pub fn read_hit<const LEN: u64>(&self, va: u64) -> Option<u64> {
        hit::<LEN>(&self.tlb_r[dtlb_index(va)], va)
    }

    #[inline]
    #[must_use]
    pub fn write_hit<const LEN: u64>(&self, va: u64) -> Option<u64> {
        hit::<LEN>(&self.tlb_w[dtlb_index(va)], va)
    }

    #[inline(always)]
    #[must_use]
    pub fn read_hit_bytes(&self, va: u64, len: u64) -> Option<u64> {
        hit_bytes(&self.tlb_r[dtlb_index(va)], va, len)
    }

    #[inline(always)]
    #[must_use]
    pub fn write_hit_bytes(&self, va: u64, len: u64) -> Option<u64> {
        hit_bytes(&self.tlb_w[dtlb_index(va)], va, len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::abi::boxed_cpu;
    use crate::types::Cpu;

    const PAGE: u64 = 1 << values::PAGE_SHIFT;
    const VPN: u64 = 0x1234;
    const HOST_DELTA: u64 = 0x4000_0000;
    const COLLIDING_VPN: u64 = VPN + DTLB_ENTRIES as u64;
    const CODE_FLAG: u64 = values::CODE_FLAG;

    fn cpu_with(read: Tlb, write: Tlb) -> std::boxed::Box<Cpu> {
        let mut cpu = boxed_cpu();
        let slot = (VPN & DTLB_INDEX_MASK) as usize;
        cpu.front.tlb_r[slot] = read;
        cpu.front.tlb_w[slot] = write;
        cpu
    }

    fn filled() -> Tlb {
        Tlb { tag: VPN, add: HOST_DELTA }
    }

    #[test]
    fn a_hit_adds_the_entry_delta_to_the_address() {
        let cpu = cpu_with(filled(), filled());
        let va = VPN * PAGE + 0x10;
        assert_eq!(cpu.front.read_hit::<8>(va), Some(va + HOST_DELTA));
        assert_eq!(cpu.front.write_hit::<1>(va), Some(va + HOST_DELTA));
    }

    #[test]
    fn the_run_time_length_form_agrees_with_the_constant_length_form() {
        let cpu = cpu_with(filled(), filled());
        for offset in [0, 1, PAGE - 16, PAGE - 8, PAGE - 4, PAGE - 1] {
            let va = VPN * PAGE + offset;
            assert_eq!(cpu.front.read_hit_bytes(va, 8), cpu.front.read_hit::<8>(va));
            assert_eq!(cpu.front.write_hit_bytes(va, 16), cpu.front.write_hit::<16>(va));
        }
    }

    #[test]
    fn an_access_that_ends_on_the_next_page_misses() {
        let cpu = cpu_with(filled(), filled());
        let last_in_page = VPN * PAGE + PAGE - 1;
        assert!(cpu.front.read_hit::<1>(last_in_page).is_some());
        assert!(cpu.front.read_hit::<2>(last_in_page).is_none());
        assert!(cpu.front.read_hit::<8>(VPN * PAGE + PAGE - 4).is_none());
        assert!(cpu.front.read_hit::<8>(VPN * PAGE + PAGE - 8).is_some());
    }

    #[test]
    fn a_page_that_maps_to_the_same_entry_misses() {
        let cpu = cpu_with(filled(), filled());
        assert!(cpu.front.read_hit::<1>(COLLIDING_VPN * PAGE).is_none());
    }

    #[test]
    fn the_code_flag_never_matches_a_page_so_stores_to_code_take_the_slow_path() {
        let flagged = Tlb { tag: VPN | CODE_FLAG, add: HOST_DELTA };
        let cpu = cpu_with(filled(), flagged);
        let va = VPN * PAGE;
        assert!(cpu.front.read_hit::<4>(va).is_some());
        assert!(cpu.front.write_hit::<4>(va).is_none());
    }

    #[test]
    fn the_invalid_tag_never_hits() {
        let invalid = Tlb { tag: values::INVALID_TAG, add: HOST_DELTA };
        let mut cpu = boxed_cpu();
        cpu.front.tlb_r.fill(invalid);
        for va in [0, VPN * PAGE, u64::MAX - PAGE, u64::MAX] {
            assert!(cpu.front.read_hit::<1>(va).is_none());
        }
    }
}
