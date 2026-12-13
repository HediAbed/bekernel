const INCREMENT: u64 = 0x9e37_79b9_7f4a_7c15;
const MIX_FIRST: u64 = 0xbf58_476d_1ce4_e5b9;
const MIX_SECOND: u64 = 0x94d0_49bb_1331_11eb;
const MIX_SHIFT_FIRST: u32 = 30;
const MIX_SHIFT_SECOND: u32 = 27;
const MIX_SHIFT_LAST: u32 = 31;
const HIGH_HALF_SHIFT: u32 = 32;
const COIN_SIDES: u64 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub low: u32,
    pub high: u32,
}

impl Span {
    #[must_use]
    pub const fn new(low: u32, high: u32) -> Self {
        Self { low, high }
    }
}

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

    pub fn next_u32(&mut self) -> u32 {
        kwemu_state::field::low_word(self.next_u64() >> HIGH_HALF_SHIFT)
    }

    pub const fn below(&mut self, bound: u64) -> u64 {
        self.next_u64() % bound
    }

    pub fn below_u32(&mut self, bound: u32) -> u32 {
        kwemu_state::field::low_word(self.below(u64::from(bound)))
    }

    pub const fn chance(&mut self, one_in: u64) -> bool {
        self.below(one_in) == 0
    }

    pub fn pick<T: Copy>(&mut self, choices: &[T]) -> T {
        let index = usize::try_from(self.below(choices.len() as u64)).unwrap_or_default();
        choices[index]
    }

    pub fn within(&mut self, span: Span) -> u32 {
        span.low + self.below_u32(span.high - span.low + 1)
    }

    pub fn index(&mut self, bound: usize) -> usize {
        usize::try_from(self.below(bound as u64)).unwrap_or_default()
    }

    pub fn flip(&mut self) -> bool {
        self.chance(COIN_SIDES)
    }

    pub fn weighted<T: Copy>(&mut self, table: &[(T, u32)]) -> T {
        let total: u64 = table.iter().map(|(_, weight)| u64::from(*weight)).sum();
        let mut at = self.below(total);
        for (item, weight) in table {
            if at < u64::from(*weight) {
                return *item;
            }
            at -= u64::from(*weight);
        }
        table[0].0
    }
}
