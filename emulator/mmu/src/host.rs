const HALF_MASK: u64 = 0xffff;
const WORD_MASK: u64 = 0xffff_ffff;

pub trait Scalar: Copy {
    const BYTES: usize;

    fn widen(self) -> u64;

    fn narrow(raw: u64) -> Self;
}

impl Scalar for u8 {
    const BYTES: usize = 1;

    fn widen(self) -> u64 {
        u64::from(self)
    }

    fn narrow(raw: u64) -> Self {
        Self::from_le_bytes([raw.to_le_bytes()[0]])
    }
}

impl Scalar for u16 {
    const BYTES: usize = 2;

    fn widen(self) -> u64 {
        u64::from(self)
    }

    fn narrow(raw: u64) -> Self {
        Self::try_from(raw & HALF_MASK).unwrap_or_default()
    }
}

impl Scalar for u32 {
    const BYTES: usize = 4;

    fn widen(self) -> u64 {
        u64::from(self)
    }

    fn narrow(raw: u64) -> Self {
        Self::try_from(raw & WORD_MASK).unwrap_or_default()
    }
}

impl Scalar for u64 {
    const BYTES: usize = 8;

    fn widen(self) -> u64 {
        self
    }

    fn narrow(raw: u64) -> Self {
        raw
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rmw {
    Add,
    And,
    Or,
    Xor,
    Swap,
}

impl Rmw {
    #[must_use]
    pub const fn apply(self, old: u64, operand: u64) -> u64 {
        match self {
            Self::Add => old.wrapping_add(operand),
            Self::And => old & operand,
            Self::Or => old | operand,
            Self::Xor => old ^ operand,
            Self::Swap => operand,
        }
    }
}

pub trait Host {
    fn read<T: Scalar>(&self, addr: u64) -> T;

    fn write<T: Scalar>(&mut self, addr: u64, value: T);

    fn read_irq(&self, addr: u64) -> u32;

    fn read_epoch(&self, addr: u64) -> u64;

    fn atomic_load<T: Scalar>(&self, addr: u64) -> T {
        self.read(addr)
    }

    fn atomic_store<T: Scalar>(&mut self, addr: u64, value: T) {
        self.write(addr, value);
    }

    fn atomic_rmw<T: Scalar>(&mut self, addr: u64, operation: Rmw, operand: T) -> T {
        let old = self.read::<T>(addr);
        self.write(addr, T::narrow(operation.apply(old.widen(), operand.widen())));
        old
    }

    fn atomic_compare_exchange<T: Scalar>(&mut self, addr: u64, expected: T, new: T) -> T {
        let old = self.read::<T>(addr);
        if old.widen() == expected.widen() {
            self.write(addr, new);
        }
        old
    }
}
