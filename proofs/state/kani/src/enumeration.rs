use crate::field::{DOUBLE_WORD_BITS, WORD_BITS, sign_extend};
use crate::operand::decode_bit_masks;
use crate::reference;

const FIELD_COUNT: u32 = 64;
const ENUMERATED_WIDTH_LIMIT: u32 = 20;
const HIGH_GARBAGE: u64 = 0xa5a5_a5a5_a5a5_a5a5;
const DATASIZES: [u32; 2] = [WORD_BITS, DOUBLE_WORD_BITS];
const N_VALUES: [u32; 2] = [0, 1];

fn logical_immediate(n: u32, stop: u32, rotation: u32, datasize: u32) -> Option<u64> {
    decode_bit_masks(n, stop, rotation, true, datasize).map(|masks| masks.wmask)
}

#[test]
fn expands_every_encoding_like_the_bit_by_bit_definition() {
    for datasize in DATASIZES {
        for n in N_VALUES {
            for stop in 0..FIELD_COUNT {
                for rotation in 0..FIELD_COUNT {
                    assert_eq!(
                        logical_immediate(n, stop, rotation, datasize),
                        reference::logical_immediate(n, stop, rotation, datasize),
                        "n {n} imms {stop} immr {rotation} size {datasize}"
                    );
                }
            }
        }
    }
}

#[test]
fn extends_every_narrow_value_like_the_mask_definition() {
    for width in 1..=ENUMERATED_WIDTH_LIMIT {
        for low in 0..(1_u64 << width) {
            let value = low | (HIGH_GARBAGE << width);
            assert_eq!(sign_extend(value, width), reference::sign_extend(value, width), "{low} at {width}");
        }
    }
}

#[test]
fn extends_the_edges_of_every_width() {
    for width in 1..=DOUBLE_WORD_BITS {
        for value in [0, 1, u64::MAX, HIGH_GARBAGE, 1_u64 << (width - 1)] {
            assert_eq!(sign_extend(value, width), reference::sign_extend(value, width), "{value} at {width}");
        }
    }
}
