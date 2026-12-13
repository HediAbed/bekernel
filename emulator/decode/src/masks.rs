use kwemu_state::flags::{NZCV_SHIFT, condition_holds};

const CONDITION_COUNT: u32 = 16;
const NZCV_COUNT: u32 = 16;

pub const CONDITION_MASKS: [u16; CONDITION_COUNT as usize] = condition_masks();

const fn condition_mask(condition: u32) -> u16 {
    let mut mask = 0_u16;
    let mut nzcv = 0;
    while nzcv < NZCV_COUNT {
        if condition_holds(nzcv << NZCV_SHIFT, condition) {
            mask |= 1 << nzcv;
        }
        nzcv += 1;
    }
    mask
}

const fn condition_masks() -> [u16; CONDITION_COUNT as usize] {
    let mut masks = [0_u16; CONDITION_COUNT as usize];
    let mut condition = 0;
    while condition < CONDITION_COUNT {
        masks[condition as usize] = condition_mask(condition);
        condition += 1;
    }
    masks
}

#[cfg(test)]
mod tests {
    use super::*;

    const EQ: usize = 0;
    const NE: usize = 1;
    const GE: usize = 10;
    const GT: usize = 12;
    const AL: usize = 14;
    const NV: usize = 15;
    const ALL_STATES: u16 = 0xffff;
    const EQ_STATES: u16 = 0xf0f0;

    #[test]
    fn condition_masks_follow_the_flag_semantics() {
        assert_eq!(CONDITION_MASKS[EQ], EQ_STATES);
        assert_eq!(CONDITION_MASKS[EQ] | CONDITION_MASKS[NE], ALL_STATES);
        assert_eq!(CONDITION_MASKS[EQ] & CONDITION_MASKS[NE], 0);
        assert_eq!(CONDITION_MASKS[AL], ALL_STATES);
        assert_eq!(CONDITION_MASKS[NV], ALL_STATES);
        assert_eq!(CONDITION_MASKS[GE].count_ones() + CONDITION_MASKS[GE ^ 1].count_ones(), 16);
        assert_eq!(CONDITION_MASKS[GT] & CONDITION_MASKS[GE ^ 1], 0);
    }
}
