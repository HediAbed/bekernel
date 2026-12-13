use super::{DOUBLE_WORD_BITS, sign_extend};
use crate::reference;

#[kani::proof]
fn sign_extension_keeps_the_low_bits_and_copies_the_top_one() {
    let value: u64 = kani::any();
    let width: u32 = kani::any();
    kani::assume((1..=DOUBLE_WORD_BITS).contains(&width));
    assert_eq!(sign_extend(value, width), reference::sign_extend(value, width));
}
