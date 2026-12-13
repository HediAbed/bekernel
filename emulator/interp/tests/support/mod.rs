#![allow(dead_code, clippy::unwrap_used)]

pub mod fake_jit;

use kwemu_decode::{Decoded, Kind, Op, decode};
use kwemu_exec::testing::FlatMemory;
use kwemu_exec::{Completion, Context, exec_group, route};
use std::cell::Cell;
use std::rc::Rc;

use kwemu_interp::block::decode_block;
use kwemu_interp::coherence::EpochCell;
use kwemu_interp::kinds::dispatch;
use kwemu_interp::{Cx, Guest, Next};
use kwemu_mmu::abi::boxed_cpu;
use kwemu_mmu::table::{block_set, exec_pair};
use kwemu_mmu::types::{BLOCK_WAYS, OP_SLOTS, XTlb};
use kwemu_mmu::{Cpu, Host, LookupError, Scalar, Tlb};
use kwemu_state::{Access, Registers, Vector};

pub const BASE: u64 = 0x4000_0000;
pub const PAGE: u64 = 4096;
pub const WRITABLE_PAGES: usize = 2;
pub const READONLY_PAGES: usize = 1;
pub const PAGES: usize = WRITABLE_PAGES + READONLY_PAGES;
pub const PC: u64 = 0x1000_0000;
pub const DTLB: u64 = 1024;
pub const EXTERNAL_IRQ: u64 = 0x9000_0000;
pub const EPOCH_ADDRESS: u64 = BASE + 0x1000;

#[derive(Clone, Debug)]
pub struct TestGuest {
    pub memory: FlatMemory,
    pub slow_loads: u64,
    pub slow_stores: u64,
    pub slow_lookups: u64,
    pub executed: u64,
    pub code_window: Option<(u64, u64)>,
    pub retires: u64,
    pub external_irq: Rc<Cell<u32>>,
    pub initial_state: u32,
    generation: u64,
}

impl TestGuest {
    pub fn new() -> Self {
        let mut memory = FlatMemory::new(BASE);
        memory.map(WRITABLE_PAGES, true).unwrap();
        memory.map(READONLY_PAGES, false).unwrap();
        Self {
            memory,
            slow_loads: 0,
            slow_stores: 0,
            slow_lookups: 0,
            executed: 0,
            code_window: None,
            retires: 0,
            external_irq: Rc::new(Cell::new(0)),
            initial_state: 0,
            generation: 0,
        }
    }

    pub fn load_code(&mut self, at: u64, words: &[u32]) {
        for (index, word) in words.iter().enumerate() {
            self.memory.write_bytes(at + 4 * index as u64, &word.to_le_bytes());
        }
    }

    fn next_generation(&mut self) -> u64 {
        self.generation += 1;
        self.generation
    }

    fn window_ends(&self, va: u64, bytes: u64) -> bool {
        self.memory.bytes(va, usize::try_from(bytes).unwrap()).is_some()
    }

    fn writable(&self, va: u64, bytes: u64) -> bool {
        let last = va.wrapping_add(bytes - 1);
        self.window_ends(va, bytes)
            && va < BASE + WRITABLE_PAGES as u64 * PAGE
            && last < BASE + WRITABLE_PAGES as u64 * PAGE
    }
}

impl Host for TestGuest {
    fn read<T: Scalar>(&self, addr: u64) -> T {
        let Some(bytes) = self.memory.bytes(addr, T::BYTES) else { return T::narrow(0) };
        let mut raw = [0_u8; 8];
        raw[..T::BYTES].copy_from_slice(bytes);
        T::narrow(u64::from_le_bytes(raw))
    }

    fn write<T: Scalar>(&mut self, addr: u64, value: T) {
        self.memory.write_bytes(addr, &value.widen().to_le_bytes()[..T::BYTES]);
    }

    fn read_irq(&self, addr: u64) -> u32 {
        if addr == EXTERNAL_IRQ {
            return self.external_irq.get();
        }
        self.read::<u32>(addr)
    }

    fn read_epoch(&self, addr: u64) -> u64 {
        self.read::<u64>(addr)
    }
}

static TEST_EPOCH: EpochCell = EpochCell::new();

impl Guest for TestGuest {
    fn epoch_cell(&self) -> &EpochCell {
        &TEST_EPOCH
    }

    fn epoch_address(&self) -> u64 {
        EPOCH_ADDRESS
    }

    fn load_slow(&mut self, cpu: &mut Cpu, va: u64, bytes: u64) -> u64 {
        self.slow_loads += 1;
        if !self.window_ends(va, bytes) {
            cpu.front.fault_addr = va;
            cpu.front.fault_access = Access::Read as u32;
            cpu.tail.a64.fault = 1;
            return 0;
        }
        let mut raw = [0_u8; 8];
        let source = self.memory.bytes(va, usize::try_from(bytes).unwrap()).unwrap();
        raw[..source.len()].copy_from_slice(source);
        u64::from_le_bytes(raw)
    }

    fn store_slow(&mut self, cpu: &mut Cpu, va: u64, bytes: u64, value: u64) -> u32 {
        self.slow_stores += 1;
        if !self.writable(va, bytes) {
            cpu.front.fault_addr = va;
            cpu.front.fault_access = Access::Write as u32;
            return kwemu_interp::guest::STORE_FAULT;
        }
        self.memory.write_bytes(va, &value.to_le_bytes()[..usize::try_from(bytes).unwrap()]);
        if self.code_window.is_some_and(|(first, last)| (first..=last).contains(&va)) {
            cpu.front.smc = 1;
            return kwemu_interp::guest::STORE_HIT_CODE;
        }
        kwemu_interp::guest::STORE_OK
    }

    fn store_n_slow(&mut self, cpu: &mut Cpu, va: u64, stride: u64, values: [u64; 4], count: u64) -> u32 {
        self.slow_stores += 1;
        if !self.writable(va, stride * count) {
            cpu.front.fault_addr = va;
            cpu.front.fault_access = Access::Write as u32;
            return kwemu_interp::guest::STORE_FAULT;
        }
        for index in 0..count {
            let at = va + index * stride;
            self.memory.write_bytes(
                at,
                &values[usize::try_from(index).unwrap()].to_le_bytes()[..usize::try_from(stride).unwrap()],
            );
        }
        kwemu_interp::guest::STORE_OK
    }

    fn retire_all(&mut self, cpu: &mut Cpu) {
        self.retires += 1;
        cpu.retire_all();
    }

    fn exec(&mut self, cpu: &mut Cpu, regs: &mut Registers, word: u32) -> Completion {
        self.executed += 1;
        let mut context =
            Context { regs, hart: &mut cpu.hart, private: &mut cpu.tail.a64, memory: &mut self.memory };
        exec_group::<_, Completion>(&mut context, route(word), word)
    }

    fn lookup_slow(&mut self, cpu: &mut Cpu, pc: u64) -> Result<usize, LookupError> {
        self.slow_lookups += 1;
        if pc & 3 != 0 {
            return Err(LookupError::Misaligned);
        }
        if self.memory.bytes(pc, 4).is_none() {
            cpu.front.fault_addr = pc;
            cpu.front.fault_access = Access::Exec as u32;
            return Err(LookupError::PageFault);
        }
        let pair = exec_pair(pc);
        let page = pc >> 12;
        let live = (0..2).find(|way| {
            let entry = &cpu.front.tlb_x[pair + way];
            entry.tag == page && entry.generation != 0
        });
        let generation = if let Some(way) = live {
            cpu.front.tlb_x[pair + way].generation
        } else {
            let fresh = self.next_generation();
            cpu.front.tlb_x[pair + 1] = cpu.front.tlb_x[pair];
            cpu.front.tlb_x[pair] = XTlb { tag: page, add: 0, generation: fresh, flags: 0 };
            fresh
        };
        let set = block_set(pc);
        let way = (0..BLOCK_WAYS).find(|&way| cpu.block(set + way).pc == pc).unwrap_or_default();
        let mut block = decode_block(&*self, cpu, pc, pc);
        block.tgen = generation;
        block.jx.st = self.initial_state;
        *cpu.block_mut(set + way) = block;
        Ok(set + way)
    }

    fn fetch(&mut self, cpu: &mut Cpu, va: u64) -> Option<u32> {
        let Some(bytes) = self.memory.bytes(va, 4) else {
            cpu.front.fault_addr = va;
            cpu.front.fault_access = Access::Exec as u32;
            return None;
        };
        Some(u32::from_le_bytes(bytes.try_into().unwrap()))
    }
}

pub fn cpu_with_window() -> Box<Cpu> {
    let mut cpu = boxed_cpu();
    cpu.front.tlb_r.fill(Tlb { tag: u64::MAX, add: 0 });
    cpu.front.tlb_w.fill(Tlb { tag: u64::MAX, add: 0 });
    for page in 0..PAGES {
        let vpn = (BASE >> 12) + page as u64;
        let entry = Tlb { tag: vpn, add: 0 };
        cpu.front.tlb_r[(vpn % DTLB) as usize] = entry;
        if page < WRITABLE_PAGES {
            cpu.front.tlb_w[(vpn % DTLB) as usize] = entry;
        }
    }
    cpu.tail.a64.isa = kwemu_state::isa::IMPLEMENTED;
    cpu
}

pub fn run_cpu() -> Box<Cpu> {
    let mut cpu = cpu_with_window();
    cpu.front.nursery = (OP_SLOTS - kwemu_state::layout::values::TEN_DEFAULT) as u64;
    cpu.front.ten_mask = kwemu_state::layout::values::TEN_DEFAULT as u64 - 1;
    cpu
}

pub fn op_word(op: &Op) -> u64 {
    u64::from_le_bytes([op.kind as u8, op.a, op.b, op.c, op.d, op.e, op.f, op.g])
}

pub fn decoded(word: u32) -> Decoded {
    decode(word, PC, false)
}

pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    pub fn below(&mut self, limit: u64) -> u64 {
        self.next() % limit
    }

    pub fn below_u32(&mut self, limit: u64) -> u32 {
        u32::try_from(self.below(limit)).unwrap()
    }

    pub fn index(&mut self, limit: usize) -> usize {
        usize::try_from(self.below(limit as u64)).unwrap()
    }
}

const EDGES: [u64; 12] = [
    0,
    1,
    2,
    0x7fff_ffff,
    0x8000_0000,
    0xffff_ffff,
    0x1_0000_0000,
    0x7fff_ffff_ffff_ffff,
    0x8000_0000_0000_0000,
    u64::MAX,
    0xffff_ffff_8000_0000,
    0x8000_0000_ffff_ffff,
];

pub fn value(random: &mut Random) -> u64 {
    match random.below(10) {
        0 => random.below(16),
        1 => random.next(),
        2 => random.next() & 0xffff_ffff,
        3 => 0_u64.wrapping_sub(random.below(16)),
        4 | 5 => EDGES[random.index(EDGES.len())],
        6 => BASE + random.below(PAGES as u64 * PAGE),
        7 => BASE + random.below(PAGES as u64) * PAGE + PAGE - random.below(20),
        8 => (BASE + random.below(PAGES as u64 * PAGE)) & !7,
        _ => random.below(4096),
    }
}

pub fn registers(random: &mut Random) -> Registers {
    let mut regs = Registers::ZERO;
    for register in &mut regs.x {
        *register = value(random);
    }
    regs.sp = value(random);
    for vector in &mut regs.v {
        *vector = Vector::new(random.next(), random.next());
    }
    regs.nzcv = random.below_u32(16) << 28;
    regs.pc = PC;
    regs
}

pub fn fill_memory(guest: &mut TestGuest, random: &mut Random) {
    for offset in 0..(PAGES as u64 * PAGE / 8) {
        guest.memory.write_bytes(BASE + offset * 8, &random.next().to_le_bytes());
    }
}

pub fn memory_bytes(guest: &TestGuest) -> Vec<u8> {
    guest.memory.bytes(BASE, PAGES * usize::try_from(PAGE).unwrap()).unwrap().to_vec()
}

pub fn group_word(random: &mut Random) -> u32 {
    let word = u32::try_from(random.next() >> 32).unwrap();
    if random.below(16) == 0 {
        let register = random.below_u32(32) << 5;
        return [0xd61f_0000, 0xd63f_0000, 0xd65f_0000][random.index(3)] | register;
    }
    let op0: u32 = match random.below(9) {
        0 | 1 => 0b1000 | random.below_u32(2),
        2 => 0b1010 | random.below_u32(2),
        3..=5 => [0b0100, 0b0110, 0b1100, 0b1110][random.index(4)],
        6 | 7 => [0b0101, 0b1101][random.index(2)],
        _ => return word,
    };
    (word & !(0xf << 25)) | (op0 << 25)
}

pub fn side_form(kind: Kind) -> Option<Kind> {
    match kind {
        Kind::Bcond => Some(Kind::BcondX),
        Kind::Cbz => Some(Kind::CbzX),
        Kind::Tbz => Some(Kind::TbzX),
        _ => None,
    }
}

pub fn tier(cpu: &mut Cpu, op: &Op, regs: &Registers, guest: &TestGuest) -> (Next, Registers, TestGuest) {
    let mut regs = *regs;
    regs.pc = 0;
    let mut guest = guest.clone();
    let next = {
        let mut cx = Cx { regs: &mut regs, cpu, guest: &mut guest, end_pc: PC + 4 };
        dispatch(&mut cx, op_word(op), || op.imm)
    };
    (next, regs, guest)
}
