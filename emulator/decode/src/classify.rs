use kwemu_state::field::{Bit, Field};

const INDEX_SHIFT: u32 = 21;
const HANDLER_COUNT: usize = 1 << (kwemu_state::field::WORD_BITS - INDEX_SHIFT);
const GROUP: Field = Field::new(28, 25);
const GROUP_COUNT: usize = 16;
const IMMEDIATE_GROUP: Field = Field::new(25, 23);
const FAMILY: Bit = Bit::new(28);
const OP2: Field = Field::new(24, 21);
const TOP_BYTE_SHIFT: u32 = 24;

const IMMEDIATE_PC_RELATIVE_LOW: u32 = 0;
const IMMEDIATE_PC_RELATIVE_HIGH: u32 = 1;
const IMMEDIATE_ADD_SUBTRACT: u32 = 2;
const IMMEDIATE_LOGICAL: u32 = 4;
const IMMEDIATE_MOVE_WIDE: u32 = 5;
const IMMEDIATE_BITFIELD: u32 = 6;
const IMMEDIATE_EXTRACT: u32 = 7;

const OP2_THREE_SOURCE_BIT: u32 = 8;
const OP2_EXTENDED_BIT: u32 = 1;
const OP2_ADC: u32 = 0;
const OP2_COMPARE: u32 = 2;
const OP2_SELECT: u32 = 4;
const OP2_SOURCE_1_AND_2: u32 = 6;

const B_BL_MASK: u32 = 0x7c;
const B_BL_VALUE: u32 = 0x14;
const COMPARE_MASK: u32 = 0x7e;
const COMPARE_VALUE: u32 = 0x34;
const TEST_VALUE: u32 = 0x36;
const CONDITIONAL_VALUE: u32 = 0x54;
const SYSTEM_VALUE: u32 = 0xd5;
const BRANCH_REGISTER_MASK: u32 = 0xfe;
const BRANCH_REGISTER_VALUE: u32 = 0xd6;

const SIMD_STRUCTURE_MASK: u32 = 0xbe00_0000;
const SIMD_STRUCTURE_VALUE: u32 = 0x0c00_0000;
const EXCLUSIVE_MASK: u32 = 0x3f00_0000;
const EXCLUSIVE_VALUE: u32 = 0x0800_0000;
const LITERAL_MASK: u32 = 0x3b00_0000;
const LITERAL_VALUE: u32 = 0x1800_0000;
const PAIR_MASK: u32 = 0x3800_0000;
const PAIR_VALUE: u32 = 0x2800_0000;
const SINGLE_VALUE: u32 = 0x3800_0000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handler {
    Generic,
    GenericEnd,
    PcRelative,
    AddSubtractImmediate,
    LogicalImmediate,
    MoveWide,
    Bitfield,
    Extract,
    BranchImmediate,
    CompareBranch,
    TestBranch,
    ConditionalBranch,
    System,
    BranchRegister,
    Literal,
    Pair,
    Single,
    LogicalShifted,
    AddSubtractShifted,
    AddSubtractExtended,
    ThreeSource,
    AddWithCarry,
    ConditionalCompare,
    ConditionalSelect,
    TwoOrOneSource,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Group {
    Unallocated,
    DataImmediate,
    Branch,
    LoadStore,
    DataRegister,
    FloatingPoint,
}

const GROUPS: [Group; GROUP_COUNT] = [
    Group::Unallocated,
    Group::Unallocated,
    Group::Unallocated,
    Group::Unallocated,
    Group::LoadStore,
    Group::DataRegister,
    Group::LoadStore,
    Group::FloatingPoint,
    Group::DataImmediate,
    Group::DataImmediate,
    Group::Branch,
    Group::Branch,
    Group::LoadStore,
    Group::DataRegister,
    Group::LoadStore,
    Group::FloatingPoint,
];

pub const HANDLERS: [Handler; HANDLER_COUNT] = handlers();

const fn handlers() -> [Handler; HANDLER_COUNT] {
    let mut table = [Handler::Generic; HANDLER_COUNT];
    let mut index = 0_u32;
    while (index as usize) < HANDLER_COUNT {
        table[index as usize] = handler_of(index << INDEX_SHIFT);
        index += 1;
    }
    table
}

pub const fn index_of(word: u32) -> usize {
    (word >> INDEX_SHIFT) as usize
}

const fn handler_of(word: u32) -> Handler {
    match GROUPS[GROUP.get(word) as usize] {
        Group::Unallocated => Handler::GenericEnd,
        Group::FloatingPoint => Handler::Generic,
        Group::DataImmediate => data_immediate(word),
        Group::Branch => branch(word),
        Group::LoadStore => load_store(word),
        Group::DataRegister => data_register(word),
    }
}

const fn data_immediate(word: u32) -> Handler {
    match IMMEDIATE_GROUP.get(word) {
        IMMEDIATE_PC_RELATIVE_LOW | IMMEDIATE_PC_RELATIVE_HIGH => Handler::PcRelative,
        IMMEDIATE_ADD_SUBTRACT => Handler::AddSubtractImmediate,
        IMMEDIATE_LOGICAL => Handler::LogicalImmediate,
        IMMEDIATE_MOVE_WIDE => Handler::MoveWide,
        IMMEDIATE_BITFIELD => Handler::Bitfield,
        IMMEDIATE_EXTRACT => Handler::Extract,
        _ => Handler::Generic,
    }
}

const fn branch(word: u32) -> Handler {
    let top = word >> TOP_BYTE_SHIFT;
    if top & B_BL_MASK == B_BL_VALUE {
        Handler::BranchImmediate
    } else if top & COMPARE_MASK == COMPARE_VALUE {
        Handler::CompareBranch
    } else if top & COMPARE_MASK == TEST_VALUE {
        Handler::TestBranch
    } else if top == CONDITIONAL_VALUE {
        Handler::ConditionalBranch
    } else if top == SYSTEM_VALUE {
        Handler::System
    } else if top & BRANCH_REGISTER_MASK == BRANCH_REGISTER_VALUE {
        Handler::BranchRegister
    } else {
        Handler::GenericEnd
    }
}

const fn load_store(word: u32) -> Handler {
    if word & SIMD_STRUCTURE_MASK == SIMD_STRUCTURE_VALUE || word & EXCLUSIVE_MASK == EXCLUSIVE_VALUE {
        Handler::Generic
    } else if word & LITERAL_MASK == LITERAL_VALUE {
        Handler::Literal
    } else if word & PAIR_MASK == PAIR_VALUE {
        Handler::Pair
    } else if word & PAIR_MASK == SINGLE_VALUE {
        Handler::Single
    } else {
        Handler::Generic
    }
}

const fn data_register(word: u32) -> Handler {
    let op2 = OP2.get(word);
    if !FAMILY.is_set(word) {
        if op2 & OP2_THREE_SOURCE_BIT == 0 {
            Handler::LogicalShifted
        } else if op2 & OP2_EXTENDED_BIT == 0 {
            Handler::AddSubtractShifted
        } else {
            Handler::AddSubtractExtended
        }
    } else if op2 & OP2_THREE_SOURCE_BIT != 0 {
        Handler::ThreeSource
    } else {
        match op2 {
            OP2_ADC => Handler::AddWithCarry,
            OP2_COMPARE => Handler::ConditionalCompare,
            OP2_SELECT => Handler::ConditionalSelect,
            OP2_SOURCE_1_AND_2 => Handler::TwoOrOneSource,
            _ => Handler::Generic,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ADD_IMMEDIATE_WORD: u32 = 0x9100_0421;
    const LDP_POST_INDEX_WORD: u32 = 0xa8c1_7bff;
    const RET_WORD: u32 = 0xd65f_03c0;
    const UDF_WORD: u32 = 0x0000_0000;
    const FMOV_WORD: u32 = 0x1e20_4000;
    const ISB_WORD: u32 = 0xd503_3fdf;
    const LDXR_WORD: u32 = 0xc85f_7c20;
    const LD1_WORD: u32 = 0x4c40_7800;

    fn handler(word: u32) -> Handler {
        HANDLERS[index_of(word)]
    }

    #[test]
    fn routes_the_main_encoding_groups() {
        assert_eq!(handler(ADD_IMMEDIATE_WORD), Handler::AddSubtractImmediate);
        assert_eq!(handler(LDP_POST_INDEX_WORD), Handler::Pair);
        assert_eq!(handler(RET_WORD), Handler::BranchRegister);
        assert_eq!(handler(UDF_WORD), Handler::GenericEnd);
        assert_eq!(handler(FMOV_WORD), Handler::Generic);
        assert_eq!(handler(ISB_WORD), Handler::System);
    }

    #[test]
    fn leaves_exclusives_and_structure_transfers_to_the_reference() {
        assert_eq!(handler(LDXR_WORD), Handler::Generic);
        assert_eq!(handler(LD1_WORD), Handler::Generic);
    }
}
