use kwemu_exec::Completion;
use kwemu_interp::block::A64Blocks;
use kwemu_interp::bridge::exec_word;
use kwemu_interp::coherence::EpochCell;
use kwemu_interp::generic::jit_generic;
use kwemu_interp::guest::{Guest, STORE_FAULT, StoreValues};
use kwemu_interp::memory::{PAIR_LANES, QUAD_PAIR_LANES};
use kwemu_interp::pass::Cx;
use kwemu_mmu::abi::LinearMemory;
use kwemu_mmu::table::lookup_slow;
use kwemu_mmu::{CompiledCode, Cpu, Host, LookupError, Mmu, Rmw, Scalar};
use kwemu_state::Registers;
use kwemu_state::field::low_word;

const WORD_STRIDE: u64 = 4;
const PAIR_COUNT: u64 = PAIR_LANES as u64;

#[derive(Clone, Copy, Debug)]
pub struct FlatGuest<'e, P> {
    epoch: &'e EpochCell,
    policy: P,
}

impl<'e, P> FlatGuest<'e, P> {
    #[must_use]
    pub const fn new(epoch: &'e EpochCell, policy: P) -> Self {
        Self { epoch, policy }
    }
}

impl<P> Host for FlatGuest<'_, P> {
    fn read<T: Scalar>(&self, addr: u64) -> T {
        LinearMemory.read::<T>(addr)
    }

    fn write<T: Scalar>(&mut self, addr: u64, value: T) {
        LinearMemory.write::<T>(addr, value);
    }

    fn read_irq(&self, addr: u64) -> u32 {
        LinearMemory.read_irq(addr)
    }

    fn read_epoch(&self, addr: u64) -> u64 {
        LinearMemory.read_epoch(addr)
    }

    fn atomic_load<T: Scalar>(&self, addr: u64) -> T {
        LinearMemory.atomic_load::<T>(addr)
    }

    fn atomic_store<T: Scalar>(&mut self, addr: u64, value: T) {
        LinearMemory.atomic_store::<T>(addr, value);
    }

    fn atomic_rmw<T: Scalar>(&mut self, addr: u64, operation: Rmw, operand: T) -> T {
        LinearMemory.atomic_rmw::<T>(addr, operation, operand)
    }

    fn atomic_compare_exchange<T: Scalar>(&mut self, addr: u64, expected: T, new: T) -> T {
        LinearMemory.atomic_compare_exchange::<T>(addr, expected, new)
    }
}

const fn lanes_of(stride: u64, count: u64) -> (u64, usize) {
    if stride == WORD_STRIDE || count == PAIR_COUNT {
        (stride, PAIR_LANES)
    } else {
        (stride, QUAD_PAIR_LANES)
    }
}

impl<P: CompiledCode + Clone> Guest for FlatGuest<'_, P> {
    fn epoch_cell(&self) -> &EpochCell {
        self.epoch
    }

    fn load_slow(&mut self, cpu: &mut Cpu, va: u64, bytes: u64) -> u64 {
        if let Ok(value) = Mmu::of(cpu, &mut LinearMemory).load_slow(va, bytes) {
            return value;
        }
        cpu.tail.a64.fault = 1;
        0
    }

    fn store_slow(&mut self, cpu: &mut Cpu, va: u64, bytes: u64, value: u64) -> u32 {
        match Mmu::of(cpu, &mut LinearMemory).store_slow(va, bytes, value) {
            Ok(()) => u32::from(cpu.front.smc != 0),
            Err(_) => STORE_FAULT,
        }
    }

    fn store_n_slow(&mut self, cpu: &mut Cpu, va: u64, stride: u64, values: StoreValues, count: u64) -> u32 {
        let (lane_bytes, lanes) = lanes_of(stride, count);
        match Mmu::of(cpu, &mut LinearMemory).store_lanes(va, lane_bytes, &values[..lanes]) {
            Ok(hit_code) => u32::from(hit_code),
            Err(_) => STORE_FAULT,
        }
    }

    fn retire_all(&mut self, cpu: &mut Cpu) {
        cpu.retire_all();
    }

    fn exec(&mut self, cpu: &mut Cpu, regs: &mut Registers, word: u32) -> Completion {
        exec_word(self.epoch, &mut LinearMemory, cpu, regs, word)
    }

    fn lookup_slow(&mut self, cpu: &mut Cpu, pc: u64) -> Result<usize, LookupError> {
        let mut policy = self.policy.clone();
        lookup_slow::<Self, A64Blocks, P>(self, &mut policy, cpu, pc)
    }

    fn fetch(&mut self, cpu: &mut Cpu, address: u64) -> Option<u32> {
        Mmu::of(cpu, &mut LinearMemory).fetch(address).ok()
    }
}

pub fn generic_call<P: CompiledCode + Clone>(
    guest: &mut FlatGuest<'_, P>,
    (regs, cpu): (&mut Registers, &mut Cpu),
    (raw, pc): (u64, u64),
) -> u64 {
    let mut cx = Cx { regs, cpu, guest, end_pc: 0 };
    jit_generic(&mut cx, low_word(raw), pc)
}
