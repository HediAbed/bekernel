use kwemu_state::Access;

use crate::error::MemoryFault;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    Byte,
    Half,
    Word,
    Double,
    Quad,
}

impl Size {
    pub const ALL: [Self; SIZE_COUNT] = [Self::Byte, Self::Half, Self::Word, Self::Double, Self::Quad];
    pub const ATOMIC: [Self; ATOMIC_SIZE_COUNT] = [Self::Byte, Self::Half, Self::Word, Self::Double];

    #[must_use]
    pub const fn bytes(self) -> u64 {
        match self {
            Self::Byte => BYTE,
            Self::Half => HALF,
            Self::Word => WORD,
            Self::Double => DOUBLE,
            Self::Quad => QUAD,
        }
    }
}

const SIZE_COUNT: usize = 5;
const ATOMIC_SIZE_COUNT: usize = 4;
const BYTE: u64 = 1;
const HALF: u64 = 2;
const WORD: u64 = 4;
const DOUBLE: u64 = 8;
const QUAD: u64 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum AtomicOperation {
    Add = 0,
    Clear = 1,
    Xor = 2,
    Set = 3,
    SignedMax = 4,
    SignedMin = 5,
    UnsignedMax = 6,
    UnsignedMin = 7,
    Swap = 8,
}

impl AtomicOperation {
    pub const ALL: [Self; OPERATION_COUNT] = [
        Self::Add,
        Self::Clear,
        Self::Xor,
        Self::Set,
        Self::SignedMax,
        Self::SignedMin,
        Self::UnsignedMax,
        Self::UnsignedMin,
        Self::Swap,
    ];
}

const OPERATION_COUNT: usize = 9;

pub trait Memory {
    fn load(&mut self, address: u64, size: Size) -> Result<u128, MemoryFault>;

    fn store(&mut self, address: u64, size: Size, value: u128) -> Result<(), MemoryFault>;

    fn probe(&mut self, address: u64, access: Access) -> Result<(), MemoryFault>;

    fn invalidate_code(&mut self, address: u64);

    fn load_atomic(&mut self, address: u64, size: Size) -> Result<u64, MemoryFault>;

    fn store_atomic(&mut self, address: u64, size: Size, value: u64) -> Result<(), MemoryFault>;

    fn read_modify_write(
        &mut self,
        address: u64,
        size: Size,
        operation: AtomicOperation,
        operand: u64,
    ) -> Result<u64, MemoryFault>;

    fn compare_exchange(
        &mut self,
        address: u64,
        size: Size,
        expected: u64,
        new: u64,
    ) -> Result<u64, MemoryFault>;

    fn compare_exchange_pair(
        &mut self,
        address: u64,
        expected: (u64, u64),
        new: (u64, u64),
    ) -> Result<(u64, u64), MemoryFault>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_powers_of_two_in_increasing_order() {
        let mut previous = 0;
        for size in Size::ALL {
            assert!(size.bytes().is_power_of_two());
            assert!(size.bytes() > previous);
            previous = size.bytes();
        }
    }

    #[test]
    fn operations_keep_their_numbers() {
        for (index, operation) in AtomicOperation::ALL.iter().enumerate() {
            assert_eq!(*operation as usize, index);
        }
    }
}
