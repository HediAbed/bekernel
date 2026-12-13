use super::quad_lanes::HALF_COUNT;

const NIBBLE_MASK: u64 = 0x1111_1111_1111_1111;
const CLASSES: u32 = 4;
const CLASS_COUNT: usize = 4;
const CLMULR_SHIFT: u32 = 1;

fn masked_classes(value: u64) -> [u64; CLASS_COUNT] {
    let mut classes = [0_u64; CLASS_COUNT];
    let mut index = 0;
    while index < CLASSES {
        classes[index as usize] = value & NIBBLE_MASK.wrapping_shl(index);
        index = index.wrapping_add(1);
    }
    classes
}

fn class_sum(x: &[u64; CLASS_COUNT], y: &[u64; CLASS_COUNT], class: u32) -> u64 {
    let mut sum = 0_u64;
    let mut index = 0;
    while index < CLASSES {
        let partner = class.wrapping_add(CLASSES).wrapping_sub(index) % CLASSES;
        sum ^= x[index as usize].wrapping_mul(y[partner as usize]);
        index = index.wrapping_add(1);
    }
    sum
}

#[must_use]
pub fn clmul(a: u64, b: u64) -> u64 {
    let x = masked_classes(a);
    let y = masked_classes(b);
    let mut result = 0_u64;
    let mut class = 0;
    while class < CLASSES {
        result |= class_sum(&x, &y, class) & NIBBLE_MASK.wrapping_shl(class);
        class = class.wrapping_add(1);
    }
    result
}

#[must_use]
pub fn clmulr(a: u64, b: u64) -> u64 {
    clmul(a.reverse_bits(), b.reverse_bits()).reverse_bits()
}

#[must_use]
pub fn clmulh(a: u64, b: u64) -> u64 {
    clmulr(a, b).wrapping_shr(CLMULR_SHIFT)
}

#[must_use]
pub fn clmul128(a: u64, b: u64) -> [u64; HALF_COUNT] {
    [clmul(a, b), clmulh(a, b)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reference(a: u64, b: u64) -> [u64; 2] {
        let mut low = 0_u64;
        let mut high = 0_u64;
        for bit in 0..64 {
            if (b >> bit) & 1 != 0 {
                low ^= a << bit;
                if bit != 0 {
                    high ^= a >> (64 - bit);
                }
            }
        }
        [low, high]
    }

    const EDGES: [u64; 8] = [0, 1, 2, 0x8000_0000_0000_0000, u64::MAX, 0x5555_5555_5555_5555, 0x87, 0x1b];

    fn next(state: &mut u64) -> u64 {
        *state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        *state ^ (*state >> 29)
    }

    #[test]
    fn matches_the_bitwise_definition_on_edges() {
        for a in EDGES {
            for b in EDGES {
                assert_eq!(clmul128(a, b), reference(a, b), "{a:x} {b:x}");
            }
        }
    }

    #[test]
    fn matches_the_bitwise_definition_on_random_operands() {
        let mut state = 3;
        for _ in 0..5000 {
            let (a, b) = (next(&mut state), next(&mut state));
            assert_eq!(clmul128(a, b), reference(a, b));
        }
    }

    #[test]
    fn known_products() {
        assert_eq!(clmul128(0b11, 0b11), [0b101, 0]);
        assert_eq!(clmul128(u64::MAX, 1), [u64::MAX, 0]);
        assert_eq!(clmul128(1 << 63, 1 << 63), [0, 1 << 62]);
    }
}
