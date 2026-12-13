use crate::ldst::ZeroLoads;
use crate::op::{Decoded, Kind, Op};
use crate::slots::{ZR_SLOT, is_stack_or_zero, vector_slot, zero_form};
use kwemu_state::field::{Field, RT, VECTOR, sign_extend};

const OPC: Field = Field::new(31, 30);
const OFFSET: Field = Field::new(23, 5);
const OFFSET_BITS: u32 = 21;
const ALIGNMENT_BITS: u32 = 2;
const OPC_SINGLE: u32 = 0;
const OPC_DOUBLE: u32 = 1;
const OPC_QUAD: u32 = 2;
const OPC_PREFETCH: u32 = 3;
const LOG2_SINGLE: u8 = 2;
const LOG2_DOUBLE: u8 = 3;
const SIGN_EXTEND_WORD: u8 = 32;

pub fn decode(word: u32, pc: u64, zero: ZeroLoads) -> Option<Decoded> {
    let address = pc.wrapping_add(sign_extend(u64::from(OFFSET.get(word)) << ALIGNMENT_BITS, OFFSET_BITS));
    let register = RT.get(word);
    let opc = OPC.get(word);
    if VECTOR.is_set(word) {
        let vector = Op { a: vector_slot(register), b: ZR_SLOT, imm: address, ..Op::of(Kind::LdrV) };
        return match opc {
            OPC_SINGLE => Some(Decoded::new(Op { d: LOG2_SINGLE, ..vector })),
            OPC_DOUBLE => Some(Decoded::new(Op { d: LOG2_DOUBLE, ..vector })),
            OPC_QUAD => Some(Decoded::new(Op { kind: Kind::LdrQI, ..vector })),
            _ => None,
        };
    }
    if opc == OPC_PREFETCH {
        return Some(Decoded::nop());
    }
    if is_stack_or_zero(register) && zero == ZeroLoads::Reject {
        return None;
    }
    let load = Op { a: zero_form(register), b: ZR_SLOT, imm: address, ..Op::of(Kind::Ldr32I) };
    Some(Decoded::new(match opc {
        OPC_SINGLE => load,
        OPC_DOUBLE => Op { kind: Kind::Ldr64I, ..load },
        _ => Op { d: SIGN_EXTEND_WORD, ..load },
    }))
}
