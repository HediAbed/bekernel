#![allow(clippy::unwrap_used)]

use kwemu_exec::Group;
use kwemu_exec::families::{ALL, ported_groups};

fn handled(group: Group) -> bool {
    ALL.iter().any(|family| family.groups.contains(&group))
}

#[test]
fn the_ported_mask_has_a_bit_for_exactly_the_groups_a_family_handles() {
    let mask = ported_groups();
    for group in Group::ALL {
        assert_eq!(mask >> (group as u32) & 1 == 1, handled(group), "{group:?}");
    }
}

#[test]
fn the_unallocated_group_is_never_ported() {
    assert_eq!(ported_groups() >> (Group::Unallocated as u32) & 1, 0);
}

#[test]
fn group_numbers_round_trip_and_unknown_numbers_are_refused() {
    for group in Group::ALL {
        assert_eq!(Group::from_raw(group as u32), Some(group));
    }
    assert_eq!(Group::from_raw(u32::MAX), None);
}
