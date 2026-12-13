mod support;

use kwemu_interp::kinds::dispatch;
use kwemu_interp::{Cx, Next};
use kwemu_state::layout::kinds::COUNT;
use kwemu_state::{Registers, layout::kinds};
use support::*;

#[test]
fn every_kind_number_reaches_a_handler_and_a_result() {
    let mut cpu = cpu_with_window();
    let mut guest = TestGuest::new();
    for code in 0..u8::try_from(COUNT).unwrap() {
        let mut regs = Registers::ZERO;
        let mut cx = Cx { regs: &mut regs, cpu: &mut cpu, guest: &mut guest, end_pc: PC + 4 };
        let next = dispatch(&mut cx, u64::from(code), || 0);
        let expected_done = matches!(
            code,
            kinds::B
                | kinds::BL
                | kinds::BR
                | kinds::BLR
                | kinds::GOTO
                | kinds::BCOND
                | kinds::CBZ
                | kinds::TBZ
        );
        if expected_done {
            assert_eq!(next, Next::Done, "kind {code}");
        }
    }
}

#[test]
fn the_kind_table_is_exhaustive_over_the_decoder_kinds() {
    assert!(kwemu_interp::kinds::covered(kwemu_decode::Kind::Generic));
    assert!(kwemu_interp::kinds::covered(kwemu_decode::Kind::Nop));
}
