use kwemu_exec::{AtomicOperation, Memory, MemoryFault, Size};
use kwemu_mmu::{AtomicOp, Host, Mmu, PageFault};
use kwemu_state::Access;

const HALF_BYTES: u64 = 8;
const HIGH_HALF_SHIFT: u32 = u64::BITS;

#[derive(Debug)]
pub struct ExecMemory<'a, H: Host> {
    mmu: Mmu<'a, H>,
    invalidated: Option<u64>,
}

const fn fault(address: u64, access: Access) -> MemoryFault {
    MemoryFault { address, access }
}

const fn operation_of(operation: AtomicOperation) -> AtomicOp {
    match operation {
        AtomicOperation::Add => AtomicOp::Add,
        AtomicOperation::Clear => AtomicOp::Clear,
        AtomicOperation::Xor => AtomicOp::Xor,
        AtomicOperation::Set => AtomicOp::Set,
        AtomicOperation::SignedMax => AtomicOp::SignedMax,
        AtomicOperation::SignedMin => AtomicOp::SignedMin,
        AtomicOperation::UnsignedMax => AtomicOp::UnsignedMax,
        AtomicOperation::UnsignedMin => AtomicOp::UnsignedMin,
        AtomicOperation::Swap => AtomicOp::Swap,
    }
}

fn low_double(value: u128) -> u64 {
    kwemu_state::field::low_double(value)
}

impl<'a, H: Host> ExecMemory<'a, H> {
    #[must_use]
    pub const fn new(mmu: Mmu<'a, H>) -> Self {
        Self { mmu, invalidated: None }
    }

    #[must_use]
    pub const fn invalidated(&self) -> Option<u64> {
        self.invalidated
    }

    fn load_quad(&mut self, address: u64) -> Result<u128, PageFault> {
        let low = self.mmu.load_bytes(address, HALF_BYTES)?;
        let high = self.mmu.load_bytes(address.wrapping_add(HALF_BYTES), HALF_BYTES)?;
        Ok(u128::from(low) | (u128::from(high) << HIGH_HALF_SHIFT))
    }

    fn store_quad(&mut self, address: u64, value: u128) -> Result<(), PageFault> {
        let halves = [low_double(value), low_double(value >> HIGH_HALF_SHIFT)];
        self.mmu.store_lanes(address, HALF_BYTES, &halves).map(drop)
    }
}

impl<H: Host> Memory for ExecMemory<'_, H> {
    fn load(&mut self, address: u64, size: Size) -> Result<u128, MemoryFault> {
        let loaded = match size {
            Size::Quad => self.load_quad(address),
            _ => self.mmu.load_bytes(address, size.bytes()).map(u128::from),
        };
        loaded.map_err(|PageFault| fault(address, Access::Read))
    }

    fn store(&mut self, address: u64, size: Size, value: u128) -> Result<(), MemoryFault> {
        let stored = match size {
            Size::Quad => self.store_quad(address, value),
            _ => self.mmu.store_bytes(address, size.bytes(), low_double(value)).map(drop),
        };
        stored.map_err(|PageFault| fault(address, Access::Write))
    }

    fn probe(&mut self, address: u64, access: Access) -> Result<(), MemoryFault> {
        self.mmu.probe(address, access).map_err(|PageFault| fault(address, access))
    }

    fn invalidate_code(&mut self, address: u64) {
        self.invalidated = Some(address);
    }

    fn load_atomic(&mut self, address: u64, size: Size) -> Result<u64, MemoryFault> {
        self.mmu.load_atomic(address, size.bytes()).map_err(|PageFault| fault(address, Access::Read))
    }

    fn store_atomic(&mut self, address: u64, size: Size, value: u64) -> Result<(), MemoryFault> {
        self.mmu.store_atomic(address, size.bytes(), value).map_err(|PageFault| fault(address, Access::Write))
    }

    fn read_modify_write(
        &mut self,
        address: u64,
        size: Size,
        operation: AtomicOperation,
        operand: u64,
    ) -> Result<u64, MemoryFault> {
        self.mmu
            .read_modify_write(address, size.bytes(), operation_of(operation), operand)
            .map_err(|PageFault| fault(address, Access::Write))
    }

    fn compare_exchange(
        &mut self,
        address: u64,
        size: Size,
        expected: u64,
        new: u64,
    ) -> Result<u64, MemoryFault> {
        self.mmu
            .compare_exchange(address, size.bytes(), expected, new)
            .map_err(|PageFault| fault(address, Access::Write))
    }

    fn compare_exchange_pair(
        &mut self,
        address: u64,
        expected: (u64, u64),
        new: (u64, u64),
    ) -> Result<(u64, u64), MemoryFault> {
        self.mmu
            .compare_exchange_pair(address, expected, new)
            .map_err(|PageFault| fault(address, Access::Write))
    }
}
