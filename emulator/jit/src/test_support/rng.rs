const INCREMENT: u64 = 0x9e37_79b9_7f4a_7c15;
const MIX_FIRST: u64 = 0xbf58_476d_1ce4_e5b9;
const MIX_SECOND: u64 = 0x94d0_49bb_1331_11eb;
const MIX_SHIFT_FIRST: u32 = 30;
const MIX_SHIFT_SECOND: u32 = 27;
const MIX_SHIFT_LAST: u32 = 31;

#[derive(Clone, Copy, Debug)]
pub struct Rng {
    state: u64,
}

impl Rng {
    #[must_use]
    pub const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    pub const fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(INCREMENT);
        let mut mixed = self.state;
        mixed = (mixed ^ (mixed >> MIX_SHIFT_FIRST)).wrapping_mul(MIX_FIRST);
        mixed = (mixed ^ (mixed >> MIX_SHIFT_SECOND)).wrapping_mul(MIX_SECOND);
        mixed ^ (mixed >> MIX_SHIFT_LAST)
    }

    pub const fn below(&mut self, bound: u64) -> u64 {
        self.next_u64() % bound
    }

    pub const fn chance(&mut self, one_in: u64) -> bool {
        self.below(one_in) == 0
    }
}
