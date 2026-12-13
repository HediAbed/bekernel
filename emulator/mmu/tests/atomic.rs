#![expect(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    reason = "the tests narrow and reinterpret values on purpose"
)]

use kwemu_mmu::testing::{FULL_PERMISSION, Fixture};
use kwemu_mmu::walk::pte;
use kwemu_mmu::{AtomicOp, Host, PageFault};
use kwemu_state::Access;

const PAGE: u64 = 0x7100_0000;
const READ_ONLY_PAGE: u64 = PAGE + 4096;
const FRAME: u64 = 3;
const READ_ONLY_FRAME: u64 = 4;
const SLOT: u64 = PAGE + 0x80;
const WIDTHS: [u64; 4] = [1, 2, 4, 8];
const OPERATIONS: [AtomicOp; 9] = [
    AtomicOp::Add,
    AtomicOp::Clear,
    AtomicOp::Xor,
    AtomicOp::Set,
    AtomicOp::SignedMax,
    AtomicOp::SignedMin,
    AtomicOp::UnsignedMax,
    AtomicOp::UnsignedMin,
    AtomicOp::Swap,
];
const VALUES: [u64; 12] = [
    0,
    1,
    0x7f,
    0x80,
    0xff,
    0x7fff,
    0x8000,
    0xffff,
    0x7fff_ffff,
    0x8000_0000,
    0xffff_ffff,
    0x8000_0000_0000_0000,
];

fn mask(bytes: u64) -> u64 {
    if bytes == 8 { u64::MAX } else { (1 << (8 * bytes)) - 1 }
}

fn signed(value: u64, bytes: u64) -> i64 {
    match bytes {
        1 => i64::from(value as u8 as i8),
        2 => i64::from(value as u16 as i16),
        4 => i64::from(value as u32 as i32),
        _ => value as i64,
    }
}

fn reference(operation: AtomicOp, old: u64, operand: u64, bytes: u64) -> u64 {
    let (old, operand) = (old & mask(bytes), operand & mask(bytes));
    let chosen = match operation {
        AtomicOp::Add => old.wrapping_add(operand),
        AtomicOp::Clear => old & !operand,
        AtomicOp::Xor => old ^ operand,
        AtomicOp::Set => old | operand,
        AtomicOp::SignedMax => {
            if signed(old, bytes) >= signed(operand, bytes) {
                old
            } else {
                operand
            }
        }
        AtomicOp::SignedMin => {
            if signed(old, bytes) <= signed(operand, bytes) {
                old
            } else {
                operand
            }
        }
        AtomicOp::UnsignedMax => old.max(operand),
        AtomicOp::UnsignedMin => old.min(operand),
        AtomicOp::Swap => operand,
    };
    chosen & mask(bytes)
}

fn fixture() -> Fixture {
    let mut fixture = Fixture::new();
    fixture.map(PAGE, FRAME, FULL_PERMISSION);
    fixture.map(READ_ONLY_PAGE, READ_ONLY_FRAME, FULL_PERMISSION & !pte::WRITABLE & !pte::DIRTY);
    fixture
}

fn store_raw(fixture: &mut Fixture, bytes: u64, value: u64) {
    let host = Fixture::data_host(FRAME) + (SLOT - PAGE);
    for index in 0..bytes {
        fixture.host.write::<u8>(host + index, (value >> (8 * index)) as u8);
    }
}

fn load_raw(fixture: &Fixture, bytes: u64) -> u64 {
    let host = Fixture::data_host(FRAME) + (SLOT - PAGE);
    (0..bytes).fold(0, |value, index| value | u64::from(fixture.host.read::<u8>(host + index)) << (8 * index))
}

#[test]
fn every_operation_returns_the_old_value_and_stores_the_result_at_every_width() {
    let mut fixture = fixture();
    for bytes in WIDTHS {
        for operation in OPERATIONS {
            for old in VALUES {
                for operand in VALUES {
                    store_raw(&mut fixture, bytes, old);
                    let returned = fixture.mmu().read_modify_write(SLOT, bytes, operation, operand);
                    assert_eq!(returned, Ok(old & mask(bytes)), "{operation:?} {bytes}");
                    assert_eq!(
                        load_raw(&fixture, bytes),
                        reference(operation, old, operand, bytes),
                        "{operation:?} {bytes} {old:#x} {operand:#x}"
                    );
                }
            }
        }
    }
}

#[test]
fn an_operation_does_not_touch_the_bytes_next_to_the_operand() {
    let mut fixture = fixture();
    let host = Fixture::data_host(FRAME) + (SLOT - PAGE);
    fixture.host.write::<u64>(host, u64::MAX);
    fixture.mmu().read_modify_write(SLOT, 2, AtomicOp::Clear, 0xffff).unwrap();
    assert_eq!(fixture.host.read::<u64>(host), 0xffff_ffff_ffff_0000);
}

#[test]
fn a_compare_exchange_stores_the_new_value_only_when_the_old_one_matches_and_returns_the_old_one() {
    let mut fixture = fixture();
    for bytes in WIDTHS {
        for old in VALUES {
            store_raw(&mut fixture, bytes, old);
            let mismatch = old ^ 1;
            assert_eq!(fixture.mmu().compare_exchange(SLOT, bytes, mismatch, 0x55), Ok(old & mask(bytes)));
            assert_eq!(load_raw(&fixture, bytes), old & mask(bytes), "{bytes}");
            assert_eq!(fixture.mmu().compare_exchange(SLOT, bytes, old, 0x55), Ok(old & mask(bytes)));
            assert_eq!(load_raw(&fixture, bytes), 0x55, "{bytes}");
        }
    }
}

#[test]
fn a_compare_exchange_ignores_the_bits_of_the_expected_value_above_the_width() {
    let mut fixture = fixture();
    store_raw(&mut fixture, 1, 0x7f);
    assert_eq!(fixture.mmu().compare_exchange(SLOT, 1, 0xabcd_ef7f, 0x21), Ok(0x7f));
    assert_eq!(load_raw(&fixture, 1), 0x21);
}

#[test]
fn a_pair_compare_exchange_swaps_both_halves_or_neither() {
    let mut fixture = fixture();
    let host = Fixture::data_host(FRAME) + (SLOT - PAGE);
    fixture.host.write::<u64>(host, 1);
    fixture.host.write::<u64>(host + 8, 2);
    assert_eq!(fixture.mmu().compare_exchange_pair(SLOT, (1, 3), (7, 8)), Ok((1, 2)));
    assert_eq!((fixture.host.read::<u64>(host), fixture.host.read::<u64>(host + 8)), (1, 2));
    assert_eq!(fixture.mmu().compare_exchange_pair(SLOT, (3, 2), (7, 8)), Ok((1, 2)));
    assert_eq!((fixture.host.read::<u64>(host), fixture.host.read::<u64>(host + 8)), (1, 2));
    assert_eq!(fixture.mmu().compare_exchange_pair(SLOT, (1, 2), (7, 8)), Ok((1, 2)));
    assert_eq!((fixture.host.read::<u64>(host), fixture.host.read::<u64>(host + 8)), (7, 8));
}

#[test]
fn atomic_loads_and_stores_move_whole_values_at_every_width() {
    let mut fixture = fixture();
    for bytes in WIDTHS {
        for value in VALUES {
            assert_eq!(fixture.mmu().store_atomic(SLOT, bytes, value), Ok(()));
            assert_eq!(load_raw(&fixture, bytes), value & mask(bytes));
            assert_eq!(fixture.mmu().load_atomic(SLOT, bytes), Ok(value & mask(bytes)));
        }
    }
}

#[test]
fn every_read_modify_write_form_needs_write_permission_even_when_it_would_change_nothing() {
    let mut fixture = fixture();
    let at = READ_ONLY_PAGE + 8;
    assert_eq!(fixture.mmu().read_modify_write(at, 8, AtomicOp::Add, 0), Err(PageFault));
    assert_eq!(fixture.cpu.front.fault_access, Access::Write as u32);
    assert_eq!(fixture.mmu().compare_exchange(at, 8, 1, 1), Err(PageFault));
    assert_eq!(fixture.mmu().compare_exchange_pair(at, (0, 0), (0, 0)), Err(PageFault));
    assert_eq!(fixture.mmu().store_atomic(at, 8, 1), Err(PageFault));
    assert_eq!(fixture.mmu().load_atomic(at, 8), Ok(0));
}

#[test]
fn an_operation_on_a_page_holding_code_ends_the_block() {
    let mut fixture = fixture();
    fixture.cpu.front.mark_code(Fixture::data_host(FRAME), 1 << 2);
    fixture.cpu.flush_all();
    fixture.mmu().read_modify_write(SLOT, 8, AtomicOp::Add, 1).unwrap();
    assert_eq!(fixture.cpu.front.smc, 1);
}
