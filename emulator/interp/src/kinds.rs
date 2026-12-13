use kwemu_decode::Kind;
use kwemu_state::layout::kinds as k;

use crate::fields::kind_of;
use crate::generic::generic_op;
use crate::guest::Guest;
use crate::handlers::mem::{QUAD_IMMEDIATE, QUAD_INDEXED, QUAD_REGISTER};
use crate::handlers::{alu, bits, branch, mem};
use crate::pass::{Cx, Next};

macro_rules! kind_table {
    ($($code:ident: $kind:ident => $handler:expr),+ $(,)?) => {
        #[inline(always)]
        pub fn dispatch<G: Guest>(cx: &mut Cx<'_, G>, w: u64, immediate: impl FnOnce() -> u64) -> Next {
            match kind_of(w) {
                $( k::$code => {
                    let imm = immediate();
                    $handler(cx, w, imm)
                } )+
                _ => unreachable!(),
            }
        }

        #[must_use]
        pub const fn covered(kind: Kind) -> bool {
            match kind {
                $( Kind::$kind => true, )+
            }
        }
    };
}

kind_table! {
    NOP: Nop => alu::nop,
    MOVI: Movi => alu::movi,
    MOVK: Movk => alu::movk,
    MOV: Mov => alu::mov,
    ADD_I: AddI => alu::add_i,
    ADDS_I: AddsI => alu::adds_i,
    LOGIC_I: LogicI => alu::logic_i,
    ANDS_I: AndsI => alu::ands_i,
    ADDSUB_R: AddsubR => alu::addsub_r,
    ADDSUBS_R: AddsubsR => alu::addsubs_r,
    ADD_RR: AddRr => alu::add_rr,
    ADDS_RR: AddsRr => alu::adds_rr,
    LOGIC_R: LogicR => alu::logic_r,
    ANDS_R: AndsR => alu::ands_r,
    LOGIC_ROR: LogicRor => alu::logic_ror,
    UBFM: Ubfm => bits::ubfm,
    SBFM: Sbfm => bits::sbfm,
    BFM: Bfm => bits::bfm,
    EXTR: Extr => bits::extr,
    LSLV: Lslv => bits::lslv,
    LSRV: Lsrv => bits::lsrv,
    ASRV: Asrv => bits::asrv,
    RORV: Rorv => bits::rorv,
    CSEL: Csel => alu::csel,
    CCMP: Ccmp => alu::ccmp,
    MADD: Madd => alu::madd,
    MADDL: Maddl => alu::maddl,
    UMULH: Umulh => alu::umulh,
    SMULH: Smulh => alu::smulh,
    UDIV: Udiv => alu::udiv,
    SDIV: Sdiv => alu::sdiv,
    REV1: Rev1 => alu::rev1,
    ADC: Adc => alu::adc,
    LDR8_I: Ldr8I => mem::ldr_i::<u8, _>,
    LDR16_I: Ldr16I => mem::ldr_i::<u16, _>,
    LDR32_I: Ldr32I => mem::ldr_i::<u32, _>,
    LDR64_I: Ldr64I => mem::ldr_i::<u64, _>,
    LDR8_W: Ldr8W => mem::ldr_w::<u8, _>,
    LDR16_W: Ldr16W => mem::ldr_w::<u16, _>,
    LDR32_W: Ldr32W => mem::ldr_w::<u32, _>,
    LDR64_W: Ldr64W => mem::ldr_w::<u64, _>,
    LDR8_R: Ldr8R => mem::ldr_r::<u8, _>,
    LDR16_R: Ldr16R => mem::ldr_r::<u16, _>,
    LDR32_R: Ldr32R => mem::ldr_r::<u32, _>,
    LDR64_R: Ldr64R => mem::ldr_r::<u64, _>,
    STR8_I: Str8I => mem::str_i::<u8, _>,
    STR16_I: Str16I => mem::str_i::<u16, _>,
    STR32_I: Str32I => mem::str_i::<u32, _>,
    STR64_I: Str64I => mem::str_i::<u64, _>,
    STR8_W: Str8W => mem::str_w::<u8, _>,
    STR16_W: Str16W => mem::str_w::<u16, _>,
    STR32_W: Str32W => mem::str_w::<u32, _>,
    STR64_W: Str64W => mem::str_w::<u64, _>,
    STR8_R: Str8R => mem::str_r::<u8, _>,
    STR16_R: Str16R => mem::str_r::<u16, _>,
    STR32_R: Str32R => mem::str_r::<u32, _>,
    STR64_R: Str64R => mem::str_r::<u64, _>,
    LDP32: Ldp32 => mem::ldp::<u32, _, false>,
    LDP64: Ldp64 => mem::ldp::<u64, _, false>,
    LDP32_W: Ldp32W => mem::ldp::<u32, _, true>,
    LDP64_W: Ldp64W => mem::ldp::<u64, _, true>,
    STP32: Stp32 => mem::stp::<u32, _, false>,
    STP64: Stp64 => mem::stp::<u64, _, false>,
    STP32_W: Stp32W => mem::stp::<u32, _, true>,
    STP64_W: Stp64W => mem::stp::<u64, _, true>,
    LDR_V: LdrV => mem::ldr_v,
    LDR_Q_I: LdrQI => mem::ldr_q::<_, QUAD_IMMEDIATE>,
    LDR_Q_W: LdrQW => mem::ldr_q::<_, QUAD_INDEXED>,
    LDR_Q_R: LdrQR => mem::ldr_q::<_, QUAD_REGISTER>,
    STR_Q_I: StrQI => mem::str_q::<_, QUAD_IMMEDIATE>,
    STR_Q_W: StrQW => mem::str_q::<_, QUAD_INDEXED>,
    STR_Q_R: StrQR => mem::str_q::<_, QUAD_REGISTER>,
    LDP_Q: LdpQ => mem::ldp_q::<_, false>,
    LDP_Q_W: LdpQW => mem::ldp_q::<_, true>,
    STP_Q: StpQ => mem::stp_q::<_, false>,
    STP_Q_W: StpQW => mem::stp_q::<_, true>,
    BCOND_X: BcondX => branch::bcond_x,
    CBZ_X: CbzX => branch::cbz_x,
    TBZ_X: TbzX => branch::tbz_x,
    B_F: BF => branch::b_f,
    BL_F: BlF => branch::bl_f,
    BCOND: Bcond => branch::bcond,
    CBZ: Cbz => branch::cbz,
    TBZ: Tbz => branch::tbz,
    B: B => branch::b,
    BL: Bl => branch::bl,
    BR: Br => branch::br,
    BLR: Blr => branch::blr,
    GOTO: Goto => branch::goto,
    GENERIC: Generic => generic_op,
}
