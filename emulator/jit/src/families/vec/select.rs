pub const SIZE_B: u8 = 0;
pub const SIZE_H: u8 = 1;
pub const SIZE_S: u8 = 2;
pub const SIZE_D: u8 = 3;

pub const SHLREG_UNSIGNED: u8 = 0;
pub const SHLREG_SIGNED: u8 = 1;

pub const CMHU_HI: u8 = 0;
pub const CMHU_HS: u8 = 1;

pub const BSL_BSL: u8 = 0;
pub const BSL_BIT: u8 = 1;
pub const BSL_BIF: u8 = 2;

pub const SHIFT_ZERO_RESULT: u8 = 1;

pub const SRI_BY_ELEMENT_SIZE: u8 = 1;

pub const SHUF_VN_VM: u8 = 0;
pub const SHUF_VN_VN: u8 = 1;
pub const SHUF_VD_VN: u8 = 2;
pub const SHUF_VN_ZERO: u8 = 3;

pub const TBL_ZERO: u8 = 0;
pub const TBX_KEEP: u8 = 1;

pub const LONG_MULL: u8 = 0;
pub const LONG_MLAL: u8 = 1;
pub const LONG_MLSL: u8 = 2;
pub const LONG_ADDSUB_LONG: u8 = 3;
pub const LONG_ADDSUB_WIDE: u8 = 4;

pub const IMMLOG_ORR: u8 = 0;
pub const IMMLOG_BIC: u8 = 1;

pub const MEM_NO_WRITEBACK: u8 = 0;
pub const MEM_POST_IMMEDIATE: u8 = 1;
pub const MEM_POST_REGISTER: u8 = 2;

pub const PAIR_NO_ALLOCATE: u8 = 0;
pub const PAIR_POST_INDEX: u8 = 1;
pub const PAIR_OFFSET: u8 = 2;
pub const PAIR_PRE_INDEX: u8 = 3;

pub const FP_ADD: u8 = 0;
pub const FP_SUB: u8 = 1;
pub const FP_MUL: u8 = 2;
pub const FP_DIV: u8 = 3;

pub const FP_MLA_ADD: u8 = 0;
pub const FP_MLA_SUB: u8 = 1;

pub const PMULL_LOW: u8 = 0;
pub const PMULL_HIGH: u8 = 1;
