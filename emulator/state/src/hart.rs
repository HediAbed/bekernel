use core::sync::atomic::{AtomicU32, Ordering};

use crate::access::TrapKind;

pub const NO_RESERVATION: u64 = u64::MAX;
pub const SHARED_MEMORY: bool = cfg!(target_feature = "atomics");

#[derive(Debug)]
#[repr(C)]
pub struct Hart {
    pub reservation: u64,
    pub trap: u32,
    pub reserved: u32,
    pub trap_value: u64,
    pub reservation_value: u64,
    pub fence_word: AtomicU32,
    pub reserved_tail: u32,
}

const _: () = {
    use crate::layout::production::hart as spec;

    assert!(core::mem::size_of::<Hart>() == spec::SIZE);
    assert!(core::mem::align_of::<Hart>() == spec::ALIGN);
    assert!(core::mem::offset_of!(Hart, reservation) == spec::offset::RESV);
    assert!(core::mem::offset_of!(Hart, trap) == spec::offset::TRAP);
    assert!(core::mem::offset_of!(Hart, reserved) == spec::offset::PAD);
    assert!(core::mem::offset_of!(Hart, trap_value) == spec::offset::TRAP_VAL);
    assert!(core::mem::offset_of!(Hart, reservation_value) == spec::offset::RESV_VAL);
    assert!(core::mem::offset_of!(Hart, fence_word) == spec::offset::FENCE_WORD);
    assert!(core::mem::offset_of!(Hart, reserved_tail) == spec::offset::PAD2);
};

impl Hart {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            reservation: NO_RESERVATION,
            trap: TrapKind::Budget as u32,
            reserved: 0,
            trap_value: 0,
            reservation_value: 0,
            fence_word: AtomicU32::new(0),
            reserved_tail: 0,
        }
    }

    pub const fn raise(&mut self, kind: TrapKind, value: u64) {
        self.trap = kind as u32;
        self.trap_value = value;
    }

    pub const fn raise_without_value(&mut self, kind: TrapKind) {
        self.trap = kind as u32;
    }

    #[must_use]
    pub const fn trap_kind(&self) -> Option<TrapKind> {
        TrapKind::from_raw(self.trap)
    }

    pub fn full_barrier(&self) {
        if SHARED_MEMORY {
            self.fence_word.fetch_add(0, Ordering::SeqCst);
        }
    }
}

impl Default for Hart {
    fn default() -> Self {
        Self::new()
    }
}

impl PartialEq for Hart {
    fn eq(&self, other: &Self) -> bool {
        self.reservation == other.reservation
            && self.trap == other.trap
            && self.trap_value == other.trap_value
            && self.reservation_value == other.reservation_value
            && self.fence_word.load(Ordering::Relaxed) == other.fence_word.load(Ordering::Relaxed)
    }
}

impl Eq for Hart {}

#[cfg(test)]
mod tests {
    use super::*;

    const VALUE: u64 = 0x1234;

    #[test]
    fn starts_without_a_reservation_or_a_trap() {
        let hart = Hart::new();
        assert_eq!(hart.reservation, NO_RESERVATION);
        assert_eq!(hart.trap_kind(), Some(TrapKind::Budget));
    }

    #[test]
    fn raising_a_trap_records_the_kind_and_the_value() {
        let mut hart = Hart::new();
        hart.raise(TrapKind::Illegal, VALUE);
        assert_eq!(hart.trap_kind(), Some(TrapKind::Illegal));
        assert_eq!(hart.trap_value, VALUE);
        hart.raise_without_value(TrapKind::Syscall);
        assert_eq!(hart.trap_kind(), Some(TrapKind::Syscall));
        assert_eq!(hart.trap_value, VALUE);
    }
}
