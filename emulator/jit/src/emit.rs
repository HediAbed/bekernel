use kwemu_mmu::types::MODULE_BUFFER_BYTES;

use crate::dispatch::{EmitExt, Generics};
use crate::locals::L_IRQ;
use crate::member::MemberRef;
use crate::placement::Placement;
use crate::region::Region;
use crate::usage::Use;
use crate::wasm::{
    BR, CALL, END, F32_REINTERPRET, F64_CONST, F64_PROMOTE, F64_REINTERPRET, GLOBAL_GET, GLOBAL_SET,
    I32_CONST, I32_LOAD, I32_WRAP, I64_CONST, LOCAL_GET, LOCAL_SET, LOCAL_TEE,
};

pub const BUF_SIZE: usize = MODULE_BUFFER_BYTES;

const LEB_PAYLOAD_MASK: u8 = 0x7f;
const LEB_CONTINUATION: u8 = 0x80;
const LEB_SHIFT: u32 = 7;
const SIGN_BIT: u8 = 0x40;
const SIMD_PREFIX: u8 = 0xfd;
const ATOMIC_PREFIX: u8 = 0xfe;
const I32_ATOMIC_LOAD: u8 = 0x10;
pub const CALL_INDIRECT: u8 = 0x11;
const INDIRECT_TYPE: u64 = 0;
const INDIRECT_TABLE: u64 = 0;
const GLOBAL_INDEX: u8 = 0;
pub const WORD_ALIGNMENT: u8 = 2;
const NO_OFFSET: u64 = 0;
const PADDED_LENGTH_BYTES: usize = 5;
const PADDED_LENGTH_PLACEHOLDER: [u8; PADDED_LENGTH_BYTES] = [0x80, 0x80, 0x80, 0x80, 0x00];
const LAST_PADDED_BYTE: usize = PADDED_LENGTH_BYTES - 1;

fn low_byte(value: u64) -> u8 {
    let [byte, ..] = value.to_le_bytes();
    byte
}

#[derive(Debug)]
#[expect(clippy::struct_excessive_bools)]
pub struct Emit<'a> {
    buf: &'a mut [u8; BUF_SIZE],
    pub pos: usize,
    pub ok: bool,
    pub mem32: bool,
    pub shared: bool,
    pub table: bool,
    pub simd: bool,
    pub chain: bool,
    pub usage: Use,
    pub nest: u32,
    pub top: u32,
    pub rg: Option<Region<'a>>,
    pub generics: Generics,
    pub member_ref: MemberRef,
    pub placement: Placement,
    pub x: EmitExt,
}

impl<'a> Emit<'a> {
    pub const fn new(buf: &'a mut [u8; BUF_SIZE], mem32: bool) -> Self {
        Self {
            buf,
            pos: 0,
            ok: true,
            mem32,
            shared: false,
            table: false,
            simd: false,
            chain: false,
            usage: Use {
                read: 0,
                write: 0,
                vread: 0,
                vwrite: 0,
                tpidr_read: false,
                tpidr_write: false,
                flags_read: false,
                flags_write: false,
            },
            member_ref: MemberRef::Fixed,
            nest: 0,
            top: 0,
            rg: None,
            generics: Generics::NONE,
            placement: Placement::Absolute,
            x: EmitExt::new(),
        }
    }

    #[must_use]
    pub const fn bytes(&self) -> &[u8; BUF_SIZE] {
        self.buf
    }

    pub fn op(&mut self, byte: u8) {
        if let Some(cell) = self.buf.get_mut(self.pos) {
            *cell = byte;
            self.pos += 1;
        } else {
            self.ok = false;
        }
    }

    pub fn ops(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.op(byte);
        }
    }

    pub fn uleb(&mut self, value: u64) {
        let mut rest = value;
        loop {
            let byte = low_byte(rest) & LEB_PAYLOAD_MASK;
            rest >>= LEB_SHIFT;
            if rest == 0 {
                return self.op(byte);
            }
            self.op(byte | LEB_CONTINUATION);
        }
    }

    pub fn sleb(&mut self, value: i64) {
        let mut rest = value;
        loop {
            let byte = low_byte(rest.cast_unsigned()) & LEB_PAYLOAD_MASK;
            rest >>= LEB_SHIFT;
            let sign_clear = byte & SIGN_BIT == 0;
            if (rest == 0 && sign_clear) || (rest == -1 && !sign_clear) {
                return self.op(byte);
            }
            self.op(byte | LEB_CONTINUATION);
        }
    }

    pub fn reserve(&mut self) -> usize {
        let at = self.pos;
        self.ops(&PADDED_LENGTH_PLACEHOLDER);
        at
    }

    pub fn patch(&mut self, at: usize) {
        if !self.ok {
            return;
        }
        let Some(length) = self.pos.checked_sub(at + PADDED_LENGTH_BYTES) else {
            return;
        };
        self.write_padded(at, u32::try_from(length).unwrap_or_default());
    }

    pub fn write_padded(&mut self, at: usize, value: u32) {
        let Some(cells) = self.buf.get_mut(at..at + PADDED_LENGTH_BYTES) else {
            return;
        };
        let mut rest = value;
        for (index, cell) in cells.iter_mut().enumerate() {
            let payload = low_byte(u64::from(rest)) & LEB_PAYLOAD_MASK;
            *cell = if index < LAST_PADDED_BYTE { payload | LEB_CONTINUATION } else { payload };
            rest >>= LEB_SHIFT;
        }
    }

    pub fn k64(&mut self, value: u64) {
        self.op(I64_CONST);
        self.sleb(value.cast_signed());
    }

    pub fn vop(&mut self, code: u32) {
        self.op(SIMD_PREFIX);
        self.uleb(u64::from(code));
    }

    pub fn vlane(&mut self, code: u32, lane: u8) {
        self.vop(code);
        self.op(lane);
    }

    pub fn k32(&mut self, value: i32) {
        self.op(I32_CONST);
        self.sleb(i64::from(value));
    }

    fn local_access(&mut self, opcode: u8, local: u32) {
        self.top = self.top.max(local);
        self.op(opcode);
        self.uleb(u64::from(local));
    }

    pub fn get(&mut self, local: u32) {
        self.local_access(LOCAL_GET, local);
    }

    pub fn set(&mut self, local: u32) {
        self.local_access(LOCAL_SET, local);
    }

    pub fn tee(&mut self, local: u32) {
        self.local_access(LOCAL_TEE, local);
    }

    pub fn kf(&mut self, value: f64) {
        self.op(F64_CONST);
        for byte in value.to_bits().to_le_bytes() {
            self.op(byte);
        }
    }

    pub fn call(&mut self, function: u32) {
        self.op(CALL);
        self.uleb(u64::from(function));
    }

    pub fn gget(&mut self) {
        self.ops(&[GLOBAL_GET, GLOBAL_INDEX]);
    }

    pub fn gset(&mut self) {
        self.ops(&[GLOBAL_SET, GLOBAL_INDEX]);
    }

    pub fn get_d(&mut self, local: u32) {
        self.get(local);
        self.op(F64_REINTERPRET);
    }

    pub fn get_s(&mut self, local: u32) {
        self.get(local);
        self.ops(&[I32_WRAP, F32_REINTERPRET, F64_PROMOTE]);
    }

    pub fn addr(&mut self) {
        if self.mem32 {
            self.op(I32_WRAP);
        }
    }

    pub fn mem(&mut self, opcode: u8, alignment: u8, offset: u64) {
        self.op(opcode);
        self.uleb(u64::from(alignment));
        self.uleb(offset);
    }

    pub fn atomic(&mut self, code: u8, alignment: u8, offset: u64) {
        self.ops(&[ATOMIC_PREFIX, code]);
        self.uleb(u64::from(alignment));
        self.uleb(offset);
    }

    pub fn irq_word(&mut self) {
        self.get(L_IRQ);
        self.addr();
        if self.shared {
            self.atomic(I32_ATOMIC_LOAD, WORD_ALIGNMENT, NO_OFFSET);
        } else {
            self.mem(I32_LOAD, WORD_ALIGNMENT, NO_OFFSET);
        }
    }

    pub fn open(&mut self, kind: u8, block_type: u8) {
        self.op(kind);
        self.op(block_type);
        self.nest = self.nest.wrapping_add(1);
    }

    pub fn close(&mut self) {
        self.op(END);
        self.nest = self.nest.wrapping_sub(1);
    }

    pub fn br_exit(&mut self) {
        self.op(BR);
        self.uleb(u64::from(self.nest.wrapping_sub(1)));
    }

    pub fn call_table(&mut self, function: u64) {
        if self.mem32 {
            let Ok(index) = i32::try_from(function) else {
                self.ok = false;
                return;
            };
            self.k32(index);
        } else {
            self.k64(function);
        }
        self.op(CALL_INDIRECT);
        self.uleb(INDIRECT_TYPE);
        self.uleb(INDIRECT_TABLE);
    }
}
