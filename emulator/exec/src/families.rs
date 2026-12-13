use crate::cases::Family;
use crate::context::Context;
use crate::dispatch::{Outcome, retire};
use crate::memory::Memory;
use crate::route::Group;

const fn handles(groups: &[Group], group: Group) -> bool {
    let mut index = 0;
    while index < groups.len() {
        if groups[index] as u32 == group as u32 {
            return true;
        }
        index = index.wrapping_add(1);
    }
    false
}

include!(concat!(env!("OUT_DIR"), "/families.rs"));

#[must_use]
pub const fn ported_groups() -> u32 {
    let mut mask = 0_u32;
    let mut index = 0;
    while index < ALL.len() {
        let mut member = 0;
        while member < ALL[index].groups.len() {
            mask |= 1_u32.wrapping_shl(ALL[index].groups[member] as u32);
            member = member.wrapping_add(1);
        }
        index = index.wrapping_add(1);
    }
    mask
}
