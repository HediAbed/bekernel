use kwemu_mmu::types::MODULE_BUFFER_BYTES;

use super::method as m;
use super::program::{Call, FLAG_MEM32, FLAG_SHARED, FLAG_SIMD, FLAG_TABLE, Stream};
use crate::emit::{BUF_SIZE, Emit};
use crate::slots;
use crate::usage::{Use, rd, wr};

pub const STATE_WORDS: usize = 8;
const WORD_POS: usize = 0;
const WORD_OK: usize = 1;
const WORD_NEST: usize = 2;
const WORD_TOP: usize = 3;
const WORD_FLAGS: usize = 4;
const WORD_RESERVED: usize = 5;
pub const FOLD_SEED: u64 = 0xcbf2_9ce4_8422_2325;
const FOLD_PRIME: u64 = 0x0000_0100_0000_01b3;
const FOLD_ROTATE: u32 = 29;
const USE_FLAG_TPIDR_READ: u64 = 1;
const USE_FLAG_TPIDR_WRITE: u64 = 2;
const USE_FLAG_FLAGS_READ: u64 = 4;
const USE_FLAG_FLAGS_WRITE: u64 = 8;
const FILL_EXTRA: u64 = 3;

pub trait Encoder {
    fn call(&mut self, call: &Call) -> u64;
}

#[must_use]
pub const fn fold(hash: u64, word: u64) -> u64 {
    (hash ^ word).wrapping_mul(FOLD_PRIME).rotate_left(FOLD_ROTATE)
}

#[must_use]
pub fn use_word(usage: Use) -> u64 {
    let flags = [
        (usage.tpidr_read, USE_FLAG_TPIDR_READ),
        (usage.tpidr_write, USE_FLAG_TPIDR_WRITE),
        (usage.flags_read, USE_FLAG_FLAGS_READ),
        (usage.flags_write, USE_FLAG_FLAGS_WRITE),
    ]
    .iter()
    .filter(|(set, _)| *set)
    .fold(0, |bits, (_, bit)| bits | bit);
    [usage.read, usage.write, usage.vread, usage.vwrite]
        .iter()
        .fold(FOLD_SEED, |hash, part| fold(hash, u64::from(*part)))
        ^ flags
}

fn low_u8(value: u64) -> u8 {
    let [byte, ..] = value.to_le_bytes();
    byte
}

fn low_u32(value: u64) -> u32 {
    let [first, second, third, fourth, ..] = value.to_le_bytes();
    u32::from_le_bytes([first, second, third, fourth])
}

fn low_i32(value: u64) -> i32 {
    low_u32(value).cast_signed()
}

#[derive(Debug)]
pub struct RustEncoder<'a> {
    emit: Emit<'a>,
    flags: u32,
    reserved: [usize; m::RESERVATIONS],
    reserved_count: usize,
}

impl<'a> RustEncoder<'a> {
    pub fn new(buf: &'a mut [u8; MODULE_BUFFER_BYTES], flags: u32) -> Self {
        buf.fill(0);
        let mut emit = Emit::new(buf, flags & FLAG_MEM32 != 0);
        emit.shared = flags & FLAG_SHARED != 0;
        emit.table = flags & FLAG_TABLE != 0;
        emit.simd = flags & FLAG_SIMD != 0;
        Self { emit, flags, reserved: [0; m::RESERVATIONS], reserved_count: 0 }
    }

    #[must_use]
    pub fn state(&self) -> [u64; STATE_WORDS] {
        let mut words = [0; STATE_WORDS];
        let values = [
            (WORD_POS, self.emit.pos as u64),
            (WORD_OK, u64::from(self.emit.ok)),
            (WORD_NEST, u64::from(self.emit.nest)),
            (WORD_TOP, u64::from(self.emit.top)),
            (WORD_FLAGS, u64::from(self.flags)),
            (WORD_RESERVED, self.reserved_count as u64),
        ];
        for (word, value) in values {
            if let Some(cell) = words.get_mut(word) {
                *cell = value;
            }
        }
        words
    }

    #[must_use]
    pub const fn bytes(&self) -> &[u8; BUF_SIZE] {
        self.emit.bytes()
    }

    fn patch_reserved(&mut self, pick: u64) {
        let live = self.reserved_count.min(m::RESERVATIONS);
        if live == 0 {
            return;
        }
        let slot = usize::try_from(pick).map_or(0, |pick| pick % live);
        if let Some(at) = self.reserved.get(slot).copied() {
            self.emit.patch(at);
        }
    }

    fn reserve(&mut self) -> u64 {
        let at = self.emit.reserve();
        if let Some(cell) = self.reserved.get_mut(self.reserved_count % m::RESERVATIONS) {
            *cell = at;
        }
        self.reserved_count += 1;
        at as u64
    }

    fn fill(&mut self, count: u64, byte: u8) {
        for _ in 0..count % (BUF_SIZE as u64 + FILL_EXTRA) {
            self.emit.op(byte);
        }
    }

    fn ops(&mut self, packed: u64, count: u64) {
        let length = usize::try_from(count % (m::MAX_OPS_BYTES + 1)).unwrap_or_default();
        let bytes = packed.to_le_bytes();
        if let Some(part) = bytes.get(..length) {
            self.emit.ops(part);
        }
    }

    fn emit_call(&mut self, call: &Call) -> u64 {
        let (a, b, c) = (call.a, call.b, call.c);
        let e = &mut self.emit;
        match call.method {
            m::OP => e.op(low_u8(a)),
            m::OPS => self.ops(a, b),
            m::ULEB => e.uleb(a),
            m::SLEB => e.sleb(a.cast_signed()),
            m::RESERVE => return self.reserve(),
            m::PATCH => self.patch_reserved(a),
            m::K64 => e.k64(a),
            m::VOP => e.vop(low_u32(a)),
            m::VLANE => e.vlane(low_u32(a), low_u8(b)),
            m::K32 => e.k32(low_i32(a)),
            m::GET => e.get(low_u32(a)),
            m::SET => e.set(low_u32(a)),
            m::TEE => e.tee(low_u32(a)),
            m::KF => e.kf(f64::from_bits(a)),
            m::CALL => e.call(low_u32(a)),
            m::GGET => e.gget(),
            m::GSET => e.gset(),
            m::GET_D => e.get_d(low_u32(a)),
            m::GET_S => e.get_s(low_u32(a)),
            m::ADDR => e.addr(),
            m::MEM => e.mem(low_u8(a), low_u8(b), c),
            m::IRQ_WORD => e.irq_word(),
            m::OPEN => e.open(low_u8(a), low_u8(b)),
            m::CLOSE if e.nest > 0 => e.close(),
            m::BR_EXIT if e.nest > 0 => e.br_exit(),
            m::CALL_TABLE => e.call_table(a),
            m::FILL => self.fill(a, low_u8(b)),
            m::SLOT_GET => slots::get(e, low_u8(a)),
            m::SLOT_SET => slots::set(e, low_u8(a)),
            m::SET_SCALAR => slots::set_scalar(e, low_u8(a)),
            m::GET_V => slots::get_v(e, low_u8(a)),
            m::SET_V => slots::set_v(e, low_u8(a)),
            m::SET_V64 => slots::set_v64(e, low_u8(a)),
            m::SET_VQ => slots::set_vq(e, low_u8(a), b & 1 == 1),
            m::LOAD_V => slots::load_v(e, low_u8(a)),
            m::STORE_V => slots::store_v(e, low_u8(a)),
            _ => return pure_call(call),
        }
        0
    }
}

fn pure_call(call: &Call) -> u64 {
    let (a, b, c) = (low_u8(call.a), low_u8(call.b), low_u8(call.c));
    match call.method {
        m::LOCAL => u64::from(slots::local(a)),
        m::OFF => slots::off(a),
        m::IS_V => u64::from(slots::is_vector_half(a)),
        m::VLOC => u64::from(slots::vloc(a)),
        m::XBIT => u64::from(crate::usage::xbit(a)),
        m::VBIT => u64::from(crate::usage::vbit(a)),
        m::RD => use_word(rd(a)),
        m::WR => use_word(wr(a)),
        m::ABC => use_word(rd(b).with(rd(c)).with(wr(a))),
        _ => 0,
    }
}

impl Encoder for RustEncoder<'_> {
    fn call(&mut self, call: &Call) -> u64 {
        self.emit_call(call)
    }
}

pub fn replay<E: Encoder>(encoder: &mut E, stream: &mut Stream, calls: u64) -> u64 {
    let mut digest = FOLD_SEED;
    for _ in 0..calls {
        digest = fold(digest, encoder.call(&stream.next_call()));
    }
    digest
}
