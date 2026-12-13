pub const FPCR_RMODE_SHIFT: u32 = 22;
pub const FPCR_RMODE_MASK: u32 = 3;
pub const FPCR_FZ: u32 = 1 << 24;
pub const FPCR_DN: u32 = 1 << 25;
pub const FPCR_AHP: u32 = 1 << 26;
pub const FPCR_MASK: u32 = FPCR_AHP | FPCR_DN | FPCR_FZ | (FPCR_RMODE_MASK << FPCR_RMODE_SHIFT);

pub const FPSR_IOC: u32 = 1 << 0;
pub const FPSR_DZC: u32 = 1 << 1;
pub const FPSR_OFC: u32 = 1 << 2;
pub const FPSR_UFC: u32 = 1 << 3;
pub const FPSR_IXC: u32 = 1 << 4;
pub const FPSR_IDC: u32 = 1 << 7;
pub const FPSR_QC: u32 = 1 << 27;
pub const FPSR_MASK: u32 = FPSR_QC | FPSR_IDC | FPSR_IXC | FPSR_UFC | FPSR_OFC | FPSR_DZC | FPSR_IOC;
