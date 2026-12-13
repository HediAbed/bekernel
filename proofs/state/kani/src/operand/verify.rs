use super::{DOUBLE_WORD_BITS, WORD_BITS, decode_bit_masks, ones, replicate};
use crate::reference;

const FIELD_COUNT: u32 = 64;
const MIN_ELEMENT_LOG: u32 = 1;
const MAX_ELEMENT_LOG: u32 = 6;

fn logical_immediate(n: u32, stop: u32, rotation: u32, datasize: u32) -> Option<u64> {
    decode_bit_masks(n, stop, rotation, true, datasize).map(|masks| masks.wmask)
}

fn replicate_by_multiplication(element: u64, element_size: u32) -> u64 {
    if element_size >= DOUBLE_WORD_BITS {
        element
    } else {
        element.wrapping_mul(u64::MAX / ones(element_size))
    }
}

#[kani::proof]
#[kani::unwind(66)]
fn logical_immediate_matches_the_bit_by_bit_definition() {
    let n: u32 = kani::any();
    let stop: u32 = kani::any();
    let rotation: u32 = kani::any();
    let datasize: u32 = kani::any();
    kani::assume(n <= 1 && stop < FIELD_COUNT && rotation < FIELD_COUNT);
    kani::assume(datasize == WORD_BITS || datasize == DOUBLE_WORD_BITS);
    assert_eq!(
        logical_immediate(n, stop, rotation, datasize),
        reference::logical_immediate(n, stop, rotation, datasize)
    );
}

#[kani::proof]
#[kani::unwind(66)]
fn logical_immediate_never_panics_for_any_fields_and_datasize_up_to_a_double_word() {
    let n: u32 = kani::any();
    let stop: u32 = kani::any();
    let rotation: u32 = kani::any();
    let datasize: u32 = kani::any();
    kani::assume(datasize <= DOUBLE_WORD_BITS);
    let _ = logical_immediate(n, stop, rotation, datasize);
}

#[kani::proof]
#[kani::unwind(8)]
fn replication_by_doubling_equals_multiplication() {
    let log_size: u32 = kani::any();
    kani::assume((MIN_ELEMENT_LOG..=MAX_ELEMENT_LOG).contains(&log_size));
    let element_size = 1_u32 << log_size;
    let element: u64 = kani::any();
    kani::assume(element <= ones(element_size));
    assert_eq!(replicate(element, element_size), replicate_by_multiplication(element, element_size));
}
