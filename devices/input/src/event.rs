pub const EV_SYN: u32 = 0;
pub const EV_KEY: u32 = 1;
pub const EV_REL: u32 = 2;
pub const EV_ABS: u32 = 3;
pub const SYN_REPORT: u32 = 0;
pub const REL_X: u32 = 0;
pub const REL_Y: u32 = 1;
pub const REL_WHEEL: u32 = 8;
pub const ABS_X: u32 = 0;
pub const ABS_Y: u32 = 1;
pub const EVENT_BYTES: usize = 12;
const RESERVED: [u8; 2] = [0, 0];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Event {
    pub device: u32,
    pub kind: u32,
    pub code: u32,
    pub value: i32,
}

fn low_word(value: u32) -> [u8; RESERVED.len()] {
    let [low, high, ..] = value.to_le_bytes();
    [low, high]
}

impl Event {
    pub fn encode_into(&self, bytes: &mut Vec<u8>) {
        bytes.extend(low_word(self.device));
        bytes.extend(low_word(self.kind));
        bytes.extend(low_word(self.code));
        bytes.extend(RESERVED);
        bytes.extend(self.value.to_le_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY_A: u32 = 30;
    const WIDE_CODE: u32 = 0x0001_0110;
    const BACKWARDS: i32 = -3;

    #[test]
    fn encodes_the_layout_the_kernel_reads() {
        let mut bytes = Vec::new();
        Event { device: 1, kind: EV_REL, code: REL_WHEEL, value: BACKWARDS }.encode_into(&mut bytes);
        assert_eq!(bytes, [1, 0, 2, 0, 8, 0, 0, 0, 0xfd, 0xff, 0xff, 0xff]);
        assert_eq!(bytes.len(), EVENT_BYTES);
    }

    #[test]
    fn keeps_the_low_sixteen_bits_of_a_wide_code() {
        let mut bytes = Vec::new();
        Event { device: 0, kind: EV_KEY, code: WIDE_CODE, value: 1 }.encode_into(&mut bytes);
        assert_eq!(bytes[4..6], [0x10, 0x01]);
        let mut narrow = Vec::new();
        Event { device: 0, kind: EV_KEY, code: KEY_A, value: 1 }.encode_into(&mut narrow);
        assert_eq!(narrow[4..6], [30, 0]);
    }
}
