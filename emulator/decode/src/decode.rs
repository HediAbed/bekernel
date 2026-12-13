use crate::classify::{HANDLERS, Handler, index_of};
use crate::op::{Decoded, Op};
use crate::{branch, dp_imm, dp_reg, ldst};

#[must_use]
pub fn decode(word: u32, pc: u64, smp: bool) -> Decoded {
    match HANDLERS[index_of(word)] {
        Handler::Generic => Decoded::generic(word, pc, false),
        Handler::GenericEnd => Decoded::generic(word, pc, true),
        Handler::PcRelative => dp_imm::pc_relative(word, pc),
        Handler::AddSubtractImmediate => dp_imm::add_subtract(word),
        Handler::LogicalImmediate => dp_imm::logical(word, pc),
        Handler::MoveWide => dp_imm::move_wide(word, pc),
        Handler::Bitfield => dp_imm::bitfield(word, pc),
        Handler::Extract => dp_imm::extract(word, pc),
        Handler::BranchImmediate => branch::branch_immediate(word, pc),
        Handler::CompareBranch => branch::compare_branch(word, pc),
        Handler::TestBranch => branch::test_branch(word, pc),
        Handler::ConditionalBranch => branch::conditional_branch(word, pc),
        Handler::System => branch::system(word, pc, smp),
        Handler::BranchRegister => branch::branch_register(word, pc),
        handler @ (Handler::Literal | Handler::Pair | Handler::Single) => ldst::decode(handler, word, pc),
        Handler::LogicalShifted => dp_reg::logical_shifted(word, pc),
        Handler::AddSubtractShifted => dp_reg::add_subtract_shifted(word, pc),
        Handler::AddSubtractExtended => dp_reg::add_subtract_extended(word, pc),
        Handler::ThreeSource => dp_reg::three_source(word, pc),
        Handler::AddWithCarry => dp_reg::add_with_carry(word, pc),
        Handler::ConditionalCompare => dp_reg::conditional_compare(word, pc),
        Handler::ConditionalSelect => dp_reg::conditional_select(word, pc),
        Handler::TwoOrOneSource => dp_reg::two_or_one_source(word, pc),
    }
}

#[must_use]
pub fn pc_relative_target(word: u32, pc: u64) -> Option<u64> {
    (HANDLERS[index_of(word)] == Handler::PcRelative).then(|| dp_imm::pc_relative_target(word, pc))
}

#[must_use]
pub fn load_into_zero(word: u32, pc: u64) -> Option<Op> {
    ldst::load_into_zero(word, pc)
}
