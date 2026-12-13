use kwemu_state::hart::NO_RESERVATION;
pub use kwemu_state::hart::SHARED_MEMORY;
use kwemu_state::layout::production::cpu::offset::PRIV;
use kwemu_state::layout::production::cpu_private::offset::{A64, HART};
use kwemu_state::layout::production::{a64_private, hart};

use crate::locals::L_T;

pub const RESERVATION_OFF: u64 = (PRIV + HART + hart::offset::RESV) as u64;
pub const RESERVATION_VALUE_OFF: u64 = (PRIV + HART + hart::offset::RESV_VAL) as u64;
pub const FENCE_OFF: u64 = (PRIV + HART + hart::offset::FENCE_WORD) as u64;
pub const EXCLUSIVE_SIZE_OFF: u64 = (PRIV + A64 + a64_private::offset::EXCL_SIZE) as u64;
pub const EXCLUSIVE_VALUE2_OFF: u64 = (PRIV + A64 + a64_private::offset::EXCL_VAL2) as u64;
pub const NO_MONITOR: u64 = NO_RESERVATION;
pub const ZERO_BLOCK_BYTES: u64 = 64;
pub const ZERO_STORE_BYTES: u64 = 8;
pub const I32_ATOMIC_RMW_ADD: u8 = 0x1e;

pub const L_HOST: u32 = L_T;
pub const L_OLD: u32 = L_T + 1;
pub const L_V: u32 = L_T + 2;
pub const L_COMPARE: u32 = L_T + 3;
pub const L_NEW: u32 = L_T + 4;
