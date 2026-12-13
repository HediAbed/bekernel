use super::lanes::Quad;

const SEED: u64 = 0x2545_f491_4f6c_dd1d;
const SHIFT_LEFT_FIRST: u32 = 13;
const SHIFT_RIGHT: u32 = 7;
const SHIFT_LEFT_SECOND: u32 = 17;
const EDGES: [u64; 6] = [0, u64::MAX, 0x8080_8080_8080_8080, 0x7f7f_7f7f_7f7f_7f7f, 0x0101_0101_0101_0101, 0x8000_0000_0000_0001];
const EDGE_PERIOD: u64 = 4;
const EDGE_SELECTOR_SHIFT: u32 = 8;

#[derive(Debug)]
pub struct Samples {
    state: u64,
}

impl Samples {
    pub const fn new() -> Self {
        Self { state: SEED }
    }

    pub fn word(&mut self) -> u64 {
        self.state ^= self.state.wrapping_shl(SHIFT_LEFT_FIRST);
        self.state ^= self.state.wrapping_shr(SHIFT_RIGHT);
        self.state ^= self.state.wrapping_shl(SHIFT_LEFT_SECOND);
        self.state
    }

    fn half(&mut self) -> u64 {
        let value = self.word();
        if value.is_multiple_of(EDGE_PERIOD) {
            let selector = value.wrapping_shr(EDGE_SELECTOR_SHIFT) % u64::try_from(EDGES.len()).unwrap_or(1);
            EDGES[usize::try_from(selector).unwrap_or(0)]
        } else {
            value
        }
    }

    pub fn quad(&mut self) -> Quad {
        [self.half(), self.half()]
    }
}
