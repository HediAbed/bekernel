pub mod values {
    pub const ABI_VERSION: usize = 5;
    pub const BLOCK_SETS: usize = 8192;
    pub const BLOCKS: usize = 32_768;
    pub const BUF_SIZE: usize = 32_768;
    pub const CODE_DONE: usize = 64;
    pub const CODE_DONE_SIDE: usize = 65;
    pub const CODE_DONE_STOP: usize = 66;
    pub const CODE_FLAG: u64 = 9_223_372_036_854_775_808;
    pub const CODE_SIDE: usize = 128;
    pub const COMPILED: usize = 2_147_483_648;
    pub const CPU_SIZE_LIMIT: usize = 10_485_760;
    pub const DROP_OTHER: usize = 4;
    pub const DROP_RING: usize = 3;
    pub const DTLB_ENTRIES: usize = 1024;
    pub const ENTERED_BIT: usize = 536_870_912;
    pub const EV_BREAKPOINT: usize = 4;
    pub const EV_BUDGET: usize = 0;
    pub const EV_COUNTER: usize = 256;
    pub const EV_FAULT: usize = 2;
    pub const EV_ILLEGAL: usize = 3;
    pub const EV_INTERRUPT: usize = 6;
    pub const EV_MISALIGNED: usize = 5;
    pub const EV_SYSCALL: usize = 1;
    pub const EXEC_TLB_SETS: usize = 1024;
    pub const GEN_WORDS_N: usize = 256;
    pub const GENERIC_END_BLOCK: usize = 2;
    pub const GENERIC_HAND_BACK: usize = 1;
    pub const GENERIC_RETIRED: usize = 0;
    pub const INVALID_TAG: u64 = 18_446_744_073_709_551_615;
    pub const ISA_AES: usize = 1;
    pub const ISA_CRC32: usize = 16;
    pub const ISA_LSE: usize = 32;
    pub const ISA_PMULL: usize = 2;
    pub const ISA_SHA1: usize = 4;
    pub const ISA_SHA2: usize = 8;
    pub const ISA_SHA3: usize = 128;
    pub const ISA_SHA512: usize = 64;
    pub const MARK_WILD: u64 = 18_446_744_073_709_551_615;
    pub const MARKS: usize = 4096;
    pub const MAX_BLOCK: usize = 64;
    pub const MAX_JL: u64 = 36_028_797_018_963_968;
    pub const MAX_MEMBERS: usize = 16;
    pub const MAX_OPS: usize = 192;
    pub const MEMBER_SHIFT: usize = 16;
    pub const NEVER: usize = 0;
    pub const NO_TGEN: u64 = 18_446_744_073_709_551_615;
    pub const NPOOL: usize = 1024;
    pub const OP_GONE: usize = 4_294_967_295;
    pub const OP_SLOTS: usize = 458_752;
    pub const PAGE_CLOSED: u64 = 9_223_372_036_854_775_808;
    pub const PAGE_SHIFT: usize = 12;
    pub const REF_BIT: usize = 1_073_741_824;
    pub const SLOT_MASK: usize = 65_535;
    pub const SLOT_NZCV: usize = 33;
    pub const SLOT_SP: usize = 31;
    pub const SLOT_TPIDR: usize = 35;
    pub const SLOT_V0: usize = 36;
    pub const SLOT_ZR: usize = 32;
    pub const STOP_BUDGET: usize = 5;
    pub const STOP_COMPILED: usize = 4;
    pub const STOP_DECODED: usize = 3;
    pub const STOP_ENTRY: usize = 1;
    pub const STOP_NONE: usize = 0;
    pub const STOP_REFERENCE: usize = 2;
    pub const TEN_DEFAULT: usize = 131_072;
    pub const TEN_RENUMBER: usize = 4_026_531_840;
    pub const TRANSFER_PAGES: usize = 16_384;
    pub const TRANSFER_SETS: usize = 4096;
}
pub mod bytes {
    pub const ABI_VERSION: u8 = 5;
    pub const CODE_DONE: u8 = 64;
    pub const CODE_DONE_SIDE: u8 = 65;
    pub const CODE_DONE_STOP: u8 = 66;
    pub const CODE_SIDE: u8 = 128;
    pub const DROP_OTHER: u8 = 4;
    pub const DROP_RING: u8 = 3;
    pub const EV_BREAKPOINT: u8 = 4;
    pub const EV_BUDGET: u8 = 0;
    pub const EV_FAULT: u8 = 2;
    pub const EV_ILLEGAL: u8 = 3;
    pub const EV_INTERRUPT: u8 = 6;
    pub const EV_MISALIGNED: u8 = 5;
    pub const EV_SYSCALL: u8 = 1;
    pub const GENERIC_END_BLOCK: u8 = 2;
    pub const GENERIC_HAND_BACK: u8 = 1;
    pub const GENERIC_RETIRED: u8 = 0;
    pub const ISA_AES: u8 = 1;
    pub const ISA_CRC32: u8 = 16;
    pub const ISA_LSE: u8 = 32;
    pub const ISA_PMULL: u8 = 2;
    pub const ISA_SHA1: u8 = 4;
    pub const ISA_SHA2: u8 = 8;
    pub const ISA_SHA3: u8 = 128;
    pub const ISA_SHA512: u8 = 64;
    pub const MAX_BLOCK: u8 = 64;
    pub const MAX_MEMBERS: u8 = 16;
    pub const MAX_OPS: u8 = 192;
    pub const MEMBER_SHIFT: u8 = 16;
    pub const NEVER: u8 = 0;
    pub const PAGE_SHIFT: u8 = 12;
    pub const SLOT_NZCV: u8 = 33;
    pub const SLOT_SP: u8 = 31;
    pub const SLOT_TPIDR: u8 = 35;
    pub const SLOT_V0: u8 = 36;
    pub const SLOT_ZR: u8 = 32;
    pub const STOP_BUDGET: u8 = 5;
    pub const STOP_COMPILED: u8 = 4;
    pub const STOP_DECODED: u8 = 3;
    pub const STOP_ENTRY: u8 = 1;
    pub const STOP_NONE: u8 = 0;
    pub const STOP_REFERENCE: u8 = 2;
}
pub mod kinds {
    pub const COUNT: usize = 90;
    pub const NOP: u8 = 0;
    pub const MOVI: u8 = 1;
    pub const MOVK: u8 = 2;
    pub const MOV: u8 = 3;
    pub const ADD_I: u8 = 4;
    pub const ADDS_I: u8 = 5;
    pub const LOGIC_I: u8 = 6;
    pub const ANDS_I: u8 = 7;
    pub const ADDSUB_R: u8 = 8;
    pub const ADDSUBS_R: u8 = 9;
    pub const ADD_RR: u8 = 10;
    pub const ADDS_RR: u8 = 11;
    pub const LOGIC_R: u8 = 12;
    pub const ANDS_R: u8 = 13;
    pub const LOGIC_ROR: u8 = 14;
    pub const UBFM: u8 = 15;
    pub const SBFM: u8 = 16;
    pub const BFM: u8 = 17;
    pub const EXTR: u8 = 18;
    pub const LSLV: u8 = 19;
    pub const LSRV: u8 = 20;
    pub const ASRV: u8 = 21;
    pub const RORV: u8 = 22;
    pub const CSEL: u8 = 23;
    pub const CCMP: u8 = 24;
    pub const MADD: u8 = 25;
    pub const MADDL: u8 = 26;
    pub const UMULH: u8 = 27;
    pub const SMULH: u8 = 28;
    pub const UDIV: u8 = 29;
    pub const SDIV: u8 = 30;
    pub const REV1: u8 = 31;
    pub const ADC: u8 = 32;
    pub const LDR8_I: u8 = 33;
    pub const LDR16_I: u8 = 34;
    pub const LDR32_I: u8 = 35;
    pub const LDR64_I: u8 = 36;
    pub const LDR8_W: u8 = 37;
    pub const LDR16_W: u8 = 38;
    pub const LDR32_W: u8 = 39;
    pub const LDR64_W: u8 = 40;
    pub const LDR8_R: u8 = 41;
    pub const LDR16_R: u8 = 42;
    pub const LDR32_R: u8 = 43;
    pub const LDR64_R: u8 = 44;
    pub const STR8_I: u8 = 45;
    pub const STR16_I: u8 = 46;
    pub const STR32_I: u8 = 47;
    pub const STR64_I: u8 = 48;
    pub const STR8_W: u8 = 49;
    pub const STR16_W: u8 = 50;
    pub const STR32_W: u8 = 51;
    pub const STR64_W: u8 = 52;
    pub const STR8_R: u8 = 53;
    pub const STR16_R: u8 = 54;
    pub const STR32_R: u8 = 55;
    pub const STR64_R: u8 = 56;
    pub const LDP32: u8 = 57;
    pub const LDP64: u8 = 58;
    pub const LDP32_W: u8 = 59;
    pub const LDP64_W: u8 = 60;
    pub const STP32: u8 = 61;
    pub const STP64: u8 = 62;
    pub const STP32_W: u8 = 63;
    pub const STP64_W: u8 = 64;
    pub const LDR_V: u8 = 65;
    pub const LDR_Q_I: u8 = 66;
    pub const LDR_Q_W: u8 = 67;
    pub const LDR_Q_R: u8 = 68;
    pub const STR_Q_I: u8 = 69;
    pub const STR_Q_W: u8 = 70;
    pub const STR_Q_R: u8 = 71;
    pub const LDP_Q: u8 = 72;
    pub const LDP_Q_W: u8 = 73;
    pub const STP_Q: u8 = 74;
    pub const STP_Q_W: u8 = 75;
    pub const BCOND_X: u8 = 76;
    pub const CBZ_X: u8 = 77;
    pub const TBZ_X: u8 = 78;
    pub const B_F: u8 = 79;
    pub const BL_F: u8 = 80;
    pub const BCOND: u8 = 81;
    pub const CBZ: u8 = 82;
    pub const TBZ: u8 = 83;
    pub const B: u8 = 84;
    pub const BL: u8 = 85;
    pub const BR: u8 = 86;
    pub const BLR: u8 = 87;
    pub const GOTO: u8 = 88;
    pub const GENERIC: u8 = 89;
}
pub mod production {
    pub mod a64_private {
        pub const SIZE: usize = 56;
        pub const ALIGN: usize = 8;
        pub mod offset {
            pub const ISA: usize = 0;
            pub const EXCL_SIZE: usize = 8;
            pub const FAULT: usize = 12;
            pub const EXCL_VAL2: usize = 16;
            pub const SEEN_EPOCH: usize = 24;
            pub const EPOCH_PTR: usize = 32;
            pub const STOP_TIER: usize = 40;
            pub const STOP_PAD: usize = 44;
            pub const STOP_BLOCK: usize = 48;
        }
    }
    pub mod aes_tab {
        pub const SIZE: usize = 4608;
        pub const ALIGN: usize = 4;
        pub mod offset {
            pub const TE: usize = 0;
            pub const TD: usize = 1024;
            pub const IM: usize = 2048;
            pub const S: usize = 3072;
            pub const IS: usize = 3328;
            pub const MC: usize = 3584;
        }
    }
    pub mod block {
        pub const SIZE: usize = 56;
        pub const ALIGN: usize = 8;
        pub mod offset {
            pub const PC: usize = 0;
            pub const TGEN: usize = 8;
            pub const HOST: usize = 16;
            pub const END_PC: usize = 24;
            pub const OP: usize = 32;
            pub const N: usize = 36;
            pub const NINSN: usize = 38;
            pub const MASK: usize = 40;
            pub const JX: usize = 48;
        }
    }
    pub mod block_state {
        pub const SIZE: usize = 8;
        pub const ALIGN: usize = 4;
        pub mod offset {
            pub const ST: usize = 0;
            pub const HITS: usize = 4;
        }
    }
    pub mod chain {
        pub const SIZE: usize = 147_560;
        pub const ALIGN: usize = 8;
        pub mod offset {
            pub const SETS: usize = 0;
            pub const CUR_SLOT: usize = 131_072;
            pub const DIRTY: usize = 131_076;
            pub const STAMP: usize = 131_080;
            pub const PAGES: usize = 131_088;
            pub const CLEARS: usize = 147_472;
        }
    }
    pub mod counters {
        pub const SIZE: usize = 216;
        pub const ALIGN: usize = 8;
        pub mod offset {
            pub const MODULE_INSNS: usize = 0;
            pub const MODULE_BYTES: usize = 8;
            pub const BLOCK_EVICTED: usize = 16;
            pub const RETURNS: usize = 24;
            pub const GENERIC_GROUP: usize = 56;
            pub const LINK: usize = 136;
            pub const MEM_CHECKS: usize = 144;
            pub const MEM_SHARED: usize = 152;
            pub const HOPS_DIRECT: usize = 160;
            pub const HOPS_DISPATCHED: usize = 168;
            pub const BLOCK_REPLACED: usize = 176;
            pub const CHAIN_HITS: usize = 184;
            pub const CHAIN_MISSES: usize = 192;
            pub const SET_PGD_CALLS: usize = 200;
            pub const RETIRE_ALL_CALLS: usize = 208;
        }
    }
    pub mod cpu {
        pub const SIZE: usize = 9_646_848;
        pub const ALIGN: usize = 8;
        pub mod offset {
            pub const PHYS_BASE: usize = 0;
            pub const PGD: usize = 8;
            pub const IRQ_PENDING: usize = 16;
            pub const BUDGET: usize = 24;
            pub const ICOUNT: usize = 32;
            pub const EV: usize = 40;
            pub const JIT_BUSY: usize = 64;
            pub const FLUSH_ALL: usize = 68;
            pub const PRIV: usize = 72;
        }
    }
    pub mod cpu_private {
        pub const SIZE: usize = 9_646_776;
        pub const ALIGN: usize = 8;
        pub mod offset {
            pub const HART: usize = 0;
            pub const FAULT_ADDR: usize = 40;
            pub const FAULT_ACCESS: usize = 48;
            pub const SMC: usize = 52;
            pub const GEN: usize = 56;
            pub const OPS_USED: usize = 64;
            pub const NURSERY: usize = 72;
            pub const TEN_HEAD: usize = 80;
            pub const TEN_TAIL: usize = 88;
            pub const TEN_MASK: usize = 96;
            pub const STATS: usize = 104;
            pub const TLB_R: usize = 1728;
            pub const TLB_W: usize = 18_112;
            pub const TLB_X: usize = 34_496;
            pub const MARKS: usize = 100_032;
            pub const BLOCKS: usize = 165_568;
            pub const VICTIM: usize = 2_000_576;
            pub const OPS: usize = 2_008_768;
            pub const JIT: usize = 9_348_800;
            pub const A64: usize = 9_498_944;
            pub const COUNTERS: usize = 9_499_000;
            pub const CHAIN: usize = 9_499_216;
        }
    }
    pub mod event {
        pub const SIZE: usize = 24;
        pub const ALIGN: usize = 8;
        pub mod offset {
            pub const KIND: usize = 0;
            pub const ACCESS: usize = 4;
            pub const ADDR: usize = 8;
            pub const INSN: usize = 16;
        }
    }
    pub mod hart {
        pub const SIZE: usize = 40;
        pub const ALIGN: usize = 8;
        pub mod offset {
            pub const RESV: usize = 0;
            pub const TRAP: usize = 8;
            pub const PAD: usize = 12;
            pub const TRAP_VAL: usize = 16;
            pub const RESV_VAL: usize = 24;
            pub const FENCE_WORD: usize = 32;
            pub const PAD2: usize = 36;
        }
    }
    pub mod jit_state {
        pub const SIZE: usize = 150_144;
        pub const ALIGN: usize = 8;
        pub mod offset {
            pub const CAPS: usize = 0;
            pub const THRESHOLD: usize = 4;
            pub const ZERO: usize = 8;
            pub const LAST_STUB: usize = 12;
            pub const HAND: usize = 16;
            pub const MAX_BYTES: usize = 20;
            pub const REGION_MAX: usize = 24;
            pub const GROW_THRESHOLD: usize = 28;
            pub const CUR: usize = 32;
            pub const GROWS: usize = 40;
            pub const EXIT_GROWS: usize = 48;
            pub const MEMBERS_TOTAL: usize = 56;
            pub const COMPILES: usize = 64;
            pub const FREES: usize = 72;
            pub const ENTRIES: usize = 80;
            pub const HANDBACKS: usize = 88;
            pub const FAILS: usize = 96;
            pub const SHORTENED: usize = 104;
            pub const SKIPS: usize = 112;
            pub const EVICTIONS: usize = 120;
            pub const OWNER: usize = 128;
            pub const MEMBERS: usize = 4224;
            pub const MEMBER_OP: usize = 36_992;
            pub const PAGE: usize = 102_528;
            pub const SIZE: usize = 110_720;
            pub const AES: usize = 112_768;
            pub const BUF: usize = 117_376;
        }
    }
    pub mod mark {
        pub const SIZE: usize = 16;
        pub const ALIGN: usize = 8;
        pub mod offset {
            pub const KEY: usize = 0;
            pub const MASK: usize = 8;
        }
    }
    pub mod op {
        pub const SIZE: usize = 16;
        pub const ALIGN: usize = 8;
        pub mod offset {
            pub const H: usize = 0;
            pub const A: usize = 1;
            pub const B: usize = 2;
            pub const C: usize = 3;
            pub const D: usize = 4;
            pub const E: usize = 5;
            pub const F: usize = 6;
            pub const G: usize = 7;
            pub const IMM: usize = 8;
        }
    }
    pub mod registers {
        pub const SIZE: usize = 800;
        pub const ALIGN: usize = 16;
        pub mod offset {
            pub const X: usize = 0;
            pub const SP: usize = 248;
            pub const PC: usize = 256;
            pub const NZCV: usize = 264;
            pub const FPCR: usize = 268;
            pub const FPSR: usize = 272;
            pub const PAD: usize = 276;
            pub const TPIDR_EL0: usize = 280;
            pub const V: usize = 288;
        }
    }
    pub mod slot {
        pub const SIZE: usize = 16;
        pub const ALIGN: usize = 8;
        pub mod offset {
            pub const LO: usize = 0;
            pub const HI: usize = 8;
        }
    }
    pub mod stats {
        pub const SIZE: usize = 1624;
        pub const ALIGN: usize = 8;
        pub mod offset {
            pub const LOOKUPS_SLOW: usize = 0;
            pub const REVALIDATED: usize = 8;
            pub const DECODED: usize = 16;
            pub const RESETS: usize = 24;
            pub const FAULTS: usize = 32;
            pub const FLUSHES: usize = 40;
            pub const STRADDLES: usize = 48;
            pub const WALKS_R: usize = 56;
            pub const WALKS_W: usize = 64;
            pub const WALKS_X: usize = 72;
            pub const CODE_STORES: usize = 80;
            pub const OP_HIST: usize = 88;
            pub const JIT: usize = 1624;
        }
    }
    pub mod tlb {
        pub const SIZE: usize = 16;
        pub const ALIGN: usize = 8;
        pub mod offset {
            pub const TAG: usize = 0;
            pub const ADD: usize = 8;
        }
    }
    pub mod transfer {
        pub const SIZE: usize = 16;
        pub const ALIGN: usize = 8;
        pub mod offset {
            pub const PC: usize = 0;
            pub const INFO: usize = 8;
        }
    }
    pub mod x_tlb {
        pub const SIZE: usize = 32;
        pub const ALIGN: usize = 8;
        pub mod offset {
            pub const TAG: usize = 0;
            pub const ADD: usize = 8;
            pub const GEN: usize = 16;
            pub const FLAGS: usize = 24;
        }
    }
}
#[macro_export]
macro_rules! assert_kind_numbers {
    ($kind:ty) => {
        const _: () = {
            assert!(<$kind>::Generic as usize + 1 == $crate::layout::kinds::COUNT);
            assert!(<$kind>::Nop as u8 == $crate::layout::kinds::NOP);
            assert!(<$kind>::Movi as u8 == $crate::layout::kinds::MOVI);
            assert!(<$kind>::Movk as u8 == $crate::layout::kinds::MOVK);
            assert!(<$kind>::Mov as u8 == $crate::layout::kinds::MOV);
            assert!(<$kind>::AddI as u8 == $crate::layout::kinds::ADD_I);
            assert!(<$kind>::AddsI as u8 == $crate::layout::kinds::ADDS_I);
            assert!(<$kind>::LogicI as u8 == $crate::layout::kinds::LOGIC_I);
            assert!(<$kind>::AndsI as u8 == $crate::layout::kinds::ANDS_I);
            assert!(<$kind>::AddsubR as u8 == $crate::layout::kinds::ADDSUB_R);
            assert!(<$kind>::AddsubsR as u8 == $crate::layout::kinds::ADDSUBS_R);
            assert!(<$kind>::AddRr as u8 == $crate::layout::kinds::ADD_RR);
            assert!(<$kind>::AddsRr as u8 == $crate::layout::kinds::ADDS_RR);
            assert!(<$kind>::LogicR as u8 == $crate::layout::kinds::LOGIC_R);
            assert!(<$kind>::AndsR as u8 == $crate::layout::kinds::ANDS_R);
            assert!(<$kind>::LogicRor as u8 == $crate::layout::kinds::LOGIC_ROR);
            assert!(<$kind>::Ubfm as u8 == $crate::layout::kinds::UBFM);
            assert!(<$kind>::Sbfm as u8 == $crate::layout::kinds::SBFM);
            assert!(<$kind>::Bfm as u8 == $crate::layout::kinds::BFM);
            assert!(<$kind>::Extr as u8 == $crate::layout::kinds::EXTR);
            assert!(<$kind>::Lslv as u8 == $crate::layout::kinds::LSLV);
            assert!(<$kind>::Lsrv as u8 == $crate::layout::kinds::LSRV);
            assert!(<$kind>::Asrv as u8 == $crate::layout::kinds::ASRV);
            assert!(<$kind>::Rorv as u8 == $crate::layout::kinds::RORV);
            assert!(<$kind>::Csel as u8 == $crate::layout::kinds::CSEL);
            assert!(<$kind>::Ccmp as u8 == $crate::layout::kinds::CCMP);
            assert!(<$kind>::Madd as u8 == $crate::layout::kinds::MADD);
            assert!(<$kind>::Maddl as u8 == $crate::layout::kinds::MADDL);
            assert!(<$kind>::Umulh as u8 == $crate::layout::kinds::UMULH);
            assert!(<$kind>::Smulh as u8 == $crate::layout::kinds::SMULH);
            assert!(<$kind>::Udiv as u8 == $crate::layout::kinds::UDIV);
            assert!(<$kind>::Sdiv as u8 == $crate::layout::kinds::SDIV);
            assert!(<$kind>::Rev1 as u8 == $crate::layout::kinds::REV1);
            assert!(<$kind>::Adc as u8 == $crate::layout::kinds::ADC);
            assert!(<$kind>::Ldr8I as u8 == $crate::layout::kinds::LDR8_I);
            assert!(<$kind>::Ldr16I as u8 == $crate::layout::kinds::LDR16_I);
            assert!(<$kind>::Ldr32I as u8 == $crate::layout::kinds::LDR32_I);
            assert!(<$kind>::Ldr64I as u8 == $crate::layout::kinds::LDR64_I);
            assert!(<$kind>::Ldr8W as u8 == $crate::layout::kinds::LDR8_W);
            assert!(<$kind>::Ldr16W as u8 == $crate::layout::kinds::LDR16_W);
            assert!(<$kind>::Ldr32W as u8 == $crate::layout::kinds::LDR32_W);
            assert!(<$kind>::Ldr64W as u8 == $crate::layout::kinds::LDR64_W);
            assert!(<$kind>::Ldr8R as u8 == $crate::layout::kinds::LDR8_R);
            assert!(<$kind>::Ldr16R as u8 == $crate::layout::kinds::LDR16_R);
            assert!(<$kind>::Ldr32R as u8 == $crate::layout::kinds::LDR32_R);
            assert!(<$kind>::Ldr64R as u8 == $crate::layout::kinds::LDR64_R);
            assert!(<$kind>::Str8I as u8 == $crate::layout::kinds::STR8_I);
            assert!(<$kind>::Str16I as u8 == $crate::layout::kinds::STR16_I);
            assert!(<$kind>::Str32I as u8 == $crate::layout::kinds::STR32_I);
            assert!(<$kind>::Str64I as u8 == $crate::layout::kinds::STR64_I);
            assert!(<$kind>::Str8W as u8 == $crate::layout::kinds::STR8_W);
            assert!(<$kind>::Str16W as u8 == $crate::layout::kinds::STR16_W);
            assert!(<$kind>::Str32W as u8 == $crate::layout::kinds::STR32_W);
            assert!(<$kind>::Str64W as u8 == $crate::layout::kinds::STR64_W);
            assert!(<$kind>::Str8R as u8 == $crate::layout::kinds::STR8_R);
            assert!(<$kind>::Str16R as u8 == $crate::layout::kinds::STR16_R);
            assert!(<$kind>::Str32R as u8 == $crate::layout::kinds::STR32_R);
            assert!(<$kind>::Str64R as u8 == $crate::layout::kinds::STR64_R);
            assert!(<$kind>::Ldp32 as u8 == $crate::layout::kinds::LDP32);
            assert!(<$kind>::Ldp64 as u8 == $crate::layout::kinds::LDP64);
            assert!(<$kind>::Ldp32W as u8 == $crate::layout::kinds::LDP32_W);
            assert!(<$kind>::Ldp64W as u8 == $crate::layout::kinds::LDP64_W);
            assert!(<$kind>::Stp32 as u8 == $crate::layout::kinds::STP32);
            assert!(<$kind>::Stp64 as u8 == $crate::layout::kinds::STP64);
            assert!(<$kind>::Stp32W as u8 == $crate::layout::kinds::STP32_W);
            assert!(<$kind>::Stp64W as u8 == $crate::layout::kinds::STP64_W);
            assert!(<$kind>::LdrV as u8 == $crate::layout::kinds::LDR_V);
            assert!(<$kind>::LdrQI as u8 == $crate::layout::kinds::LDR_Q_I);
            assert!(<$kind>::LdrQW as u8 == $crate::layout::kinds::LDR_Q_W);
            assert!(<$kind>::LdrQR as u8 == $crate::layout::kinds::LDR_Q_R);
            assert!(<$kind>::StrQI as u8 == $crate::layout::kinds::STR_Q_I);
            assert!(<$kind>::StrQW as u8 == $crate::layout::kinds::STR_Q_W);
            assert!(<$kind>::StrQR as u8 == $crate::layout::kinds::STR_Q_R);
            assert!(<$kind>::LdpQ as u8 == $crate::layout::kinds::LDP_Q);
            assert!(<$kind>::LdpQW as u8 == $crate::layout::kinds::LDP_Q_W);
            assert!(<$kind>::StpQ as u8 == $crate::layout::kinds::STP_Q);
            assert!(<$kind>::StpQW as u8 == $crate::layout::kinds::STP_Q_W);
            assert!(<$kind>::BcondX as u8 == $crate::layout::kinds::BCOND_X);
            assert!(<$kind>::CbzX as u8 == $crate::layout::kinds::CBZ_X);
            assert!(<$kind>::TbzX as u8 == $crate::layout::kinds::TBZ_X);
            assert!(<$kind>::BF as u8 == $crate::layout::kinds::B_F);
            assert!(<$kind>::BlF as u8 == $crate::layout::kinds::BL_F);
            assert!(<$kind>::Bcond as u8 == $crate::layout::kinds::BCOND);
            assert!(<$kind>::Cbz as u8 == $crate::layout::kinds::CBZ);
            assert!(<$kind>::Tbz as u8 == $crate::layout::kinds::TBZ);
            assert!(<$kind>::B as u8 == $crate::layout::kinds::B);
            assert!(<$kind>::Bl as u8 == $crate::layout::kinds::BL);
            assert!(<$kind>::Br as u8 == $crate::layout::kinds::BR);
            assert!(<$kind>::Blr as u8 == $crate::layout::kinds::BLR);
            assert!(<$kind>::Goto as u8 == $crate::layout::kinds::GOTO);
            assert!(<$kind>::Generic as u8 == $crate::layout::kinds::GENERIC);
        };
    };
}
