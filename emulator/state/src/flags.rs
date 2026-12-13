pub const N: u32 = 1 << 31;
pub const Z: u32 = 1 << 30;
pub const C: u32 = 1 << 29;
pub const V: u32 = 1 << 28;
pub const NZCV_SHIFT: u32 = 28;
pub const NZCV_MASK: u32 = N | Z | C | V;
pub const CONDITION_MASK: u32 = 0xf;
pub const NEVER_INVERTED: u32 = 15;
const GROUP_Z: u32 = 0;
const GROUP_C: u32 = 1;
const GROUP_N: u32 = 2;
const GROUP_V: u32 = 3;
const GROUP_HI: u32 = 4;
const GROUP_GE: u32 = 5;
const GROUP_GT: u32 = 6;

#[must_use]
pub const fn condition_holds(nzcv: u32, condition: u32) -> bool {
    let condition = condition & CONDITION_MASK;
    let n = nzcv & N != 0;
    let z = nzcv & Z != 0;
    let c = nzcv & C != 0;
    let v = nzcv & V != 0;
    let holds = match condition.wrapping_shr(1) {
        GROUP_Z => z,
        GROUP_C => c,
        GROUP_N => n,
        GROUP_V => v,
        GROUP_HI => c && !z,
        GROUP_GE => n == v,
        GROUP_GT => n == v && !z,
        _ => true,
    };
    if condition & 1 != 0 && condition != NEVER_INVERTED { !holds } else { holds }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_CONDITIONS: u32 = 16;

    #[test]
    fn conditions_pair_up_with_their_inverses_except_nv() {
        for nzcv in 0..ALL_CONDITIONS {
            let flags = nzcv << NZCV_SHIFT;
            for condition in (0..ALL_CONDITIONS).step_by(2) {
                let inverse = condition_holds(flags, condition + 1);
                let direct = condition_holds(flags, condition);
                assert_eq!(direct, !inverse || condition + 1 == NEVER_INVERTED, "{condition} {flags:x}");
            }
        }
        assert!(condition_holds(0, NEVER_INVERTED));
    }
}
