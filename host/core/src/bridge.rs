pub const NAME_SEPARATOR: char = '\n';

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Signature {
    pub params: usize,
    pub returns_word: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    GuestToOwn,
    OwnToGuest,
    GuestToRing,
    RingLoad,
    RingStore,
    RingAdd,
    RingCompareExchange,
    RingNotify,
    RingWait,
    GuestRaise,
}

const COPY: Signature = Signature { params: 3, returns_word: false };
const UPDATE: Signature = Signature { params: 2, returns_word: false };
const READ: Signature = Signature { params: 1, returns_word: true };
const SIGNAL: Signature = Signature { params: 1, returns_word: false };
const EXCHANGE: Signature = Signature { params: 3, returns_word: true };
const WAIT: Signature = Signature { params: 3, returns_word: false };

impl Slot {
    pub const ALL: [Self; 10] = [
        Self::GuestToOwn,
        Self::OwnToGuest,
        Self::GuestToRing,
        Self::RingLoad,
        Self::RingStore,
        Self::RingAdd,
        Self::RingCompareExchange,
        Self::RingNotify,
        Self::RingWait,
        Self::GuestRaise,
    ];

    #[must_use]
    pub const fn index(self) -> u32 {
        self as u32
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::GuestToOwn => "guest_to_own",
            Self::OwnToGuest => "own_to_guest",
            Self::GuestToRing => "guest_to_ring",
            Self::RingLoad => "ring_load",
            Self::RingStore => "ring_store",
            Self::RingAdd => "ring_add",
            Self::RingCompareExchange => "ring_compare_exchange",
            Self::RingNotify => "ring_notify",
            Self::RingWait => "ring_wait",
            Self::GuestRaise => "guest_raise",
        }
    }

    #[must_use]
    pub const fn signature(self) -> Signature {
        match self {
            Self::GuestToOwn | Self::OwnToGuest | Self::GuestToRing => COPY,
            Self::RingStore | Self::RingAdd | Self::GuestRaise => UPDATE,
            Self::RingLoad => READ,
            Self::RingNotify => SIGNAL,
            Self::RingCompareExchange => EXCHANGE,
            Self::RingWait => WAIT,
        }
    }
}

#[must_use]
pub fn names() -> String {
    let names: Vec<&str> = Slot::ALL.iter().map(|slot| slot.name()).collect();
    names.join(&NAME_SEPARATOR.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slot_index_is_its_position_in_the_list_the_loader_is_given() {
        let listed = names();
        for slot in Slot::ALL {
            let at = listed.split(NAME_SEPARATOR).position(|name| name == slot.name());
            assert_eq!(at, Some(slot.index() as usize));
        }
    }

    #[test]
    fn every_name_is_distinct() {
        let mut listed: Vec<&str> = Slot::ALL.iter().map(|slot| slot.name()).collect();
        listed.sort_unstable();
        listed.dedup();
        assert_eq!(listed.len(), Slot::ALL.len());
    }
}
