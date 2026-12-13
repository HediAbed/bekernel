use kwemu_state::field::{Bit, Field, low_word, rd};
use kwemu_state::flags::NZCV_MASK;
use kwemu_state::status::{FPCR_MASK, FPSR_MASK};
use kwemu_state::{Exit, NO_RESERVATION, TrapKind};

use super::maintenance::{invalidate_instruction, probe_read, zero_block};
use super::registers::{COUNTER_FREQUENCY, CTR, DCZID, MIDR, MPIDR, id_register};
use crate::context::Context;
use crate::error::MemoryFault;
use crate::memory::Memory;

const READ: Bit = Bit::new(21);
const OP0: Field = Field::new(20, 19);
const OP1: Field = Field::new(18, 16);
const CRN: Field = Field::new(15, 12);
const CRM: Field = Field::new(11, 8);
const OP2: Field = Field::new(7, 5);
const OP0_HINT: u32 = 0;
const OP0_CACHE: u32 = 1;
const OP1_USER: u32 = 3;
const RT_NONE: u32 = 31;
const CRN_HINT: u32 = 2;
const CRN_BARRIER: u32 = 3;
const OP2_CLREX: u32 = 2;
const OP2_DSB: u32 = 4;
const OP2_DMB: u32 = 5;
const OP2_ISB: u32 = 6;
const CRN_CACHE: u32 = 7;
const OP2_CACHE: u32 = 1;
const CRM_ZVA: u32 = 4;
const CRM_IVAU: u32 = 5;
const CRM_CVAC: u32 = 10;
const CRM_CVAU: u32 = 11;
const CRM_CIVAC: u32 = 14;
const ID_OP0: u32 = 3;
const ID_OP1: u32 = 0;
const ID_CRN: u32 = 0;
const ID_CRM_FIRST: u32 = 2;
const OP0_SHIFT: u32 = 14;
const OP1_SHIFT: u32 = 11;
const CRN_SHIFT: u32 = 7;
pub(super) const CRM_SHIFT: u32 = 3;
const TPIDR_EL0: u32 = encoding(3, 3, 13, 0, 2);
const TPIDRRO_EL0: u32 = encoding(3, 3, 13, 0, 3);
const NZCV: u32 = encoding(3, 3, 4, 2, 0);
const FPCR: u32 = encoding(3, 3, 4, 4, 0);
const FPSR: u32 = encoding(3, 3, 4, 4, 1);
const DCZID_EL0: u32 = encoding(3, 3, 0, 0, 7);
const CTR_EL0: u32 = encoding(3, 3, 0, 0, 1);
const CNTFRQ_EL0: u32 = encoding(3, 3, 14, 0, 0);
const CNTVCT_EL0: u32 = encoding(3, 3, 14, 0, 2);
const MIDR_EL1: u32 = encoding(3, 0, 0, 0, 0);
const MPIDR_EL1: u32 = encoding(3, 0, 0, 0, 5);
const REVIDR_EL1: u32 = encoding(3, 0, 0, 0, 6);

const fn encoding(op0: u32, op1: u32, crn: u32, crm: u32, op2: u32) -> u32 {
    op0.wrapping_shl(OP0_SHIFT)
        | op1.wrapping_shl(OP1_SHIFT)
        | crn.wrapping_shl(CRN_SHIFT)
        | crm.wrapping_shl(CRM_SHIFT)
        | op2
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SysReg {
    TpidrEl0,
    Nzcv,
    Fpcr,
    Fpsr,
    TpidrroEl0,
    DczidEl0,
    CtrEl0,
    CntfrqEl0,
    CntvctEl0,
    MidrEl1,
    MpidrEl1,
    RevidrEl1,
    Id,
}

fn sysreg(op0: u32, op1: u32, crn: u32, crm: u32, op2: u32) -> Option<SysReg> {
    if op0 == ID_OP0 && op1 == ID_OP1 && crn == ID_CRN && crm >= ID_CRM_FIRST {
        return Some(SysReg::Id);
    }
    match encoding(op0, op1, crn, crm, op2) {
        TPIDR_EL0 => Some(SysReg::TpidrEl0),
        TPIDRRO_EL0 => Some(SysReg::TpidrroEl0),
        NZCV => Some(SysReg::Nzcv),
        FPCR => Some(SysReg::Fpcr),
        FPSR => Some(SysReg::Fpsr),
        DCZID_EL0 => Some(SysReg::DczidEl0),
        CTR_EL0 => Some(SysReg::CtrEl0),
        CNTFRQ_EL0 => Some(SysReg::CntfrqEl0),
        CNTVCT_EL0 => Some(SysReg::CntvctEl0),
        MIDR_EL1 => Some(SysReg::MidrEl1),
        MPIDR_EL1 => Some(SysReg::MpidrEl1),
        REVIDR_EL1 => Some(SysReg::RevidrEl1),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug)]
struct Fields {
    op1: u32,
    crn: u32,
    crm: u32,
    op2: u32,
    rt: u32,
}

pub fn exec<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Result<Exit, MemoryFault> {
    let fields = Fields {
        op1: OP1.get(word),
        crn: CRN.get(word),
        crm: CRM.get(word),
        op2: OP2.get(word),
        rt: rd(word),
    };
    match OP0.get(word) {
        OP0_HINT => Ok(hint_or_barrier(cx, word, &fields)),
        OP0_CACHE => cache_operation(cx, word, &fields),
        op0 => Ok(register_access(cx, word, op0, &fields)),
    }
}

fn hint_or_barrier<M: Memory>(cx: &mut Context<'_, M>, word: u32, fields: &Fields) -> Exit {
    if READ.is_set(word) || fields.op1 != OP1_USER || fields.rt != RT_NONE {
        return cx.illegal(word);
    }
    match fields.crn {
        CRN_HINT => {}
        CRN_BARRIER => match fields.op2 {
            OP2_CLREX => cx.hart.reservation = NO_RESERVATION,
            OP2_DSB | OP2_DMB => cx.barrier(),
            OP2_ISB => {}
            _ => return cx.illegal(word),
        },
        _ => return cx.illegal(word),
    }
    Exit::Next
}

fn cache_operation<M: Memory>(
    cx: &mut Context<'_, M>,
    word: u32,
    fields: &Fields,
) -> Result<Exit, MemoryFault> {
    if READ.is_set(word) || fields.op1 != OP1_USER || fields.crn != CRN_CACHE || fields.op2 != OP2_CACHE {
        return Ok(cx.illegal(word));
    }
    let address = cx.regs.xr(fields.rt);
    match fields.crm {
        CRM_ZVA => zero_block(cx, address)?,
        CRM_CVAC | CRM_CVAU | CRM_CIVAC => probe_read(cx, address)?,
        CRM_IVAU => invalidate_instruction(cx, address),
        _ => return Ok(cx.illegal(word)),
    }
    Ok(Exit::Next)
}

fn register_access<M: Memory>(cx: &mut Context<'_, M>, word: u32, op0: u32, fields: &Fields) -> Exit {
    let Some(register) = sysreg(op0, fields.op1, fields.crn, fields.crm, fields.op2) else {
        return cx.illegal(word);
    };
    if READ.is_set(word) { read_register(cx, register, fields) } else { write_register(cx, word, register, fields.rt) }
}

fn read_register<M: Memory>(cx: &mut Context<'_, M>, register: SysReg, fields: &Fields) -> Exit {
    let value = match register {
        SysReg::CntvctEl0 => {
            cx.hart.raise(TrapKind::Counter, u64::from(fields.rt));
            return Exit::Trap;
        }
        SysReg::TpidrEl0 => cx.regs.tpidr_el0,
        SysReg::Nzcv => u64::from(cx.regs.nzcv),
        SysReg::Fpcr => u64::from(cx.regs.fpcr),
        SysReg::Fpsr => u64::from(cx.regs.fpsr),
        SysReg::TpidrroEl0 | SysReg::RevidrEl1 => 0,
        SysReg::DczidEl0 => DCZID,
        SysReg::CtrEl0 => CTR,
        SysReg::CntfrqEl0 => COUNTER_FREQUENCY,
        SysReg::MidrEl1 => MIDR,
        SysReg::MpidrEl1 => MPIDR,
        SysReg::Id => id_register(cx.isa(), fields.crm, fields.op2),
    };
    cx.regs.set_x(fields.rt, value);
    Exit::Next
}

fn write_register<M: Memory>(cx: &mut Context<'_, M>, word: u32, register: SysReg, rt: u32) -> Exit {
    let value = low_word(cx.regs.xr(rt));
    match register {
        SysReg::TpidrEl0 => cx.regs.tpidr_el0 = cx.regs.xr(rt),
        SysReg::Nzcv => cx.regs.nzcv = value & NZCV_MASK,
        SysReg::Fpcr => cx.regs.fpcr = value & FPCR_MASK,
        SysReg::Fpsr => cx.regs.fpsr = value & FPSR_MASK,
        _ => return cx.illegal(word),
    }
    Exit::Next
}
