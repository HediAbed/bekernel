const DIGEST_SEED: u64 = 0xcbf2_9ce4_8422_2325;
const DIGEST_PRIME: u64 = 0x0000_0100_0000_01b3;
const DIGEST_ROTATE: u32 = 29;
const WORD_BYTES: usize = 8;
const RANDOM_FIRST_SHIFT: u32 = 13;
const RANDOM_SECOND_SHIFT: u32 = 7;
const RANDOM_THIRD_SHIFT: u32 = 17;
const RANDOM_MULTIPLIER: u64 = 0x2545_f491_4f6c_dd1d;

#[derive(Clone, Copy, Debug)]
pub struct Digest(u64);

impl Default for Digest {
    fn default() -> Self {
        Self::new()
    }
}

impl Digest {
    #[must_use]
    pub const fn new() -> Self {
        Self(DIGEST_SEED)
    }

    pub const fn push(&mut self, word: u64) {
        self.0 = (self.0 ^ word).wrapping_mul(DIGEST_PRIME).rotate_left(DIGEST_ROTATE);
    }

    pub fn push_bytes(&mut self, bytes: &[u8]) {
        self.push(bytes.len() as u64);
        for chunk in bytes.chunks(WORD_BYTES) {
            let mut word = [0_u8; WORD_BYTES];
            word[..chunk.len()].copy_from_slice(chunk);
            self.push(u64::from_le_bytes(word));
        }
    }

    #[must_use]
    pub const fn finish(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Random(u64);

impl Random {
    #[must_use]
    pub const fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub const fn next(&mut self) -> u64 {
        self.0 ^= self.0 << RANDOM_FIRST_SHIFT;
        self.0 ^= self.0 >> RANDOM_SECOND_SHIFT;
        self.0 ^= self.0 << RANDOM_THIRD_SHIFT;
        self.0.wrapping_mul(RANDOM_MULTIPLIER)
    }

    pub const fn below(&mut self, limit: u64) -> u64 {
        self.next() % limit
    }

    pub fn index(&mut self, limit: usize) -> usize {
        usize::try_from(self.below(limit as u64)).unwrap_or_default()
    }
}

pub fn assert_frozen(name: &str, actual: u64, frozen: u64) {
    assert_eq!(
        actual, frozen,
        "{name}: the digest is {actual:#018x}, the frozen result is {frozen:#018x}; behaviour changed"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_digest_depends_on_every_word_and_on_their_order() {
        let mut first = Digest::new();
        first.push(1);
        first.push(2);
        let mut swapped = Digest::new();
        swapped.push(2);
        swapped.push(1);
        let mut shorter = Digest::new();
        shorter.push(1);
        assert_ne!(first.finish(), swapped.finish());
        assert_ne!(first.finish(), shorter.finish());
    }

    #[test]
    fn bytes_of_different_length_never_digest_alike() {
        let mut short = Digest::new();
        short.push_bytes(&[1, 0]);
        let mut long = Digest::new();
        long.push_bytes(&[1, 0, 0]);
        assert_ne!(short.finish(), long.finish());
    }

    #[test]
    fn a_seed_always_makes_the_same_sequence() {
        let mut one = Random::new(7);
        let mut two = Random::new(7);
        assert_eq!((one.next(), one.next()), (two.next(), two.next()));
        assert!(one.below(10) < 10);
    }
}
