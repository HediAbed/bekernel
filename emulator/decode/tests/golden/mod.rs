use kwemu_decode::{Kind, Op};

pub const GOLDEN_PC: u64 = 0x10000;

pub struct Golden {
    pub word: u32,
    pub op: Op,
    pub ends: bool,
}

pub const GOLDEN: [Golden; 84] = [
    Golden {
        word: 0xd503_201f,
        op: Op { kind: Kind::Nop, a: 0, b: 0, c: 0, d: 0, e: 0, f: 0, g: 0, imm: 0x0 },
        ends: false,
    },
    Golden {
        word: 0xd280_0020,
        op: Op { kind: Kind::Movi, a: 0, b: 0, c: 0, d: 0, e: 0, f: 0, g: 0, imm: 0x1 },
        ends: false,
    },
    Golden {
        word: 0xf2a8_866b,
        op: Op { kind: Kind::Movk, a: 11, b: 0, c: 0, d: 16, e: 51, f: 68, g: 0, imm: 0xffff_ffff_0000_ffff },
        ends: false,
    },
    Golden {
        word: 0xaa00_03e2,
        op: Op { kind: Kind::Mov, a: 2, b: 0, c: 0, d: 0, e: 0, f: 0, g: 0, imm: 0xffff_ffff_ffff_ffff },
        ends: false,
    },
    Golden {
        word: 0x9100_0400,
        op: Op { kind: Kind::AddI, a: 0, b: 0, c: 0, d: 0, e: 0, f: 0, g: 0, imm: 0x1 },
        ends: false,
    },
    Golden {
        word: 0xf100_0421,
        op: Op { kind: Kind::AddsI, a: 1, b: 1, c: 0, d: 0, e: 1, f: 1, g: 0, imm: 0xffff_ffff_ffff_fffe },
        ends: false,
    },
    Golden {
        word: 0x927c_ec1f,
        op: Op { kind: Kind::LogicI, a: 31, b: 0, c: 0, d: 0, e: 1, f: 0, g: 0, imm: 0xffff_ffff_ffff_fff0 },
        ends: false,
    },
    Golden {
        word: 0xf270_0eff,
        op: Op { kind: Kind::AndsI, a: 32, b: 23, c: 0, d: 0, e: 0, f: 0, g: 0, imm: 0xf_0000 },
        ends: false,
    },
    Golden {
        word: 0x8b2a_4161,
        op: Op { kind: Kind::AddsubR, a: 1, b: 11, c: 10, d: 32, e: 32, f: 0, g: 0, imm: 0xffff_ffff },
        ends: false,
    },
    Golden {
        word: 0x6b2e_01bf,
        op: Op { kind: Kind::AddsubsR, a: 32, b: 13, c: 14, d: 56, e: 56, f: 0, g: 9, imm: 0xff },
        ends: false,
    },
    Golden {
        word: 0x8b1f_0024,
        op: Op { kind: Kind::AddRr, a: 4, b: 1, c: 32, d: 0, e: 0, f: 0, g: 0, imm: 0xffff_ffff_ffff_ffff },
        ends: false,
    },
    Golden {
        word: 0xeb09_017f,
        op: Op { kind: Kind::AddsRr, a: 32, b: 11, c: 9, d: 0, e: 0, f: 0, g: 1, imm: 0xffff_ffff_ffff_ffff },
        ends: false,
    },
    Golden {
        word: 0x0a09_014a,
        op: Op { kind: Kind::LogicR, a: 10, b: 10, c: 9, d: 0, e: 0, f: 0, g: 9, imm: 0xffff_ffff_ffff_ffff },
        ends: false,
    },
    Golden {
        word: 0x6a09_0113,
        op: Op { kind: Kind::AndsR, a: 19, b: 8, c: 9, d: 0, e: 0, f: 0, g: 10, imm: 0xffff_ffff_ffff_ffff },
        ends: false,
    },
    Golden {
        word: 0x8af0_45f2,
        op: Op { kind: Kind::LogicRor, a: 18, b: 15, c: 16, d: 17, e: 0, f: 0, g: 5, imm: 0x0 },
        ends: false,
    },
    Golden {
        word: 0x531d_710a,
        op: Op { kind: Kind::Ubfm, a: 10, b: 8, c: 0, d: 35, e: 35, f: 3, g: 0, imm: 0x0 },
        ends: false,
    },
    Golden {
        word: 0x9340_7d29,
        op: Op { kind: Kind::Sbfm, a: 9, b: 9, c: 0, d: 32, e: 32, f: 0, g: 0, imm: 0x0 },
        ends: false,
    },
    Golden {
        word: 0x3300_092a,
        op: Op { kind: Kind::Bfm, a: 10, b: 9, c: 0, d: 61, e: 61, f: 0, g: 32, imm: 0x7 },
        ends: false,
    },
    Golden {
        word: 0x1389_0529,
        op: Op { kind: Kind::Extr, a: 9, b: 9, c: 9, d: 1, e: 32, f: 0, g: 0, imm: 0x0 },
        ends: false,
    },
    Golden {
        word: 0x1aca_216c,
        op: Op { kind: Kind::Lslv, a: 12, b: 11, c: 10, d: 32, e: 0, f: 0, g: 0, imm: 0x0 },
        ends: false,
    },
    Golden {
        word: 0x1ac9_264b,
        op: Op { kind: Kind::Lsrv, a: 11, b: 18, c: 9, d: 32, e: 0, f: 0, g: 0, imm: 0x0 },
        ends: false,
    },
    Golden {
        word: 0x9ace_29f0,
        op: Op { kind: Kind::Asrv, a: 16, b: 15, c: 14, d: 0, e: 0, f: 0, g: 0, imm: 0x0 },
        ends: false,
    },
    Golden {
        word: 0x9ace_2df0,
        op: Op { kind: Kind::Rorv, a: 16, b: 15, c: 14, d: 0, e: 0, f: 0, g: 0, imm: 0x0 },
        ends: false,
    },
    Golden {
        word: 0x1a9f_17e9,
        op: Op { kind: Kind::Csel, a: 9, b: 32, c: 32, d: 0, e: 0, f: 0, g: 0, imm: 0x5_0f0f },
        ends: false,
    },
    Golden {
        word: 0xfa4b_01a0,
        op: Op { kind: Kind::Ccmp, a: 0, b: 13, c: 11, d: 0, e: 0, f: 0, g: 0, imm: 0x10_f0f0 },
        ends: false,
    },
    Golden {
        word: 0x9b09_7d42,
        op: Op { kind: Kind::Madd, a: 2, b: 10, c: 9, d: 32, e: 0, f: 0, g: 0, imm: 0x0 },
        ends: false,
    },
    Golden {
        word: 0x9bb2_442a,
        op: Op { kind: Kind::Maddl, a: 10, b: 1, c: 18, d: 17, e: 0, f: 0, g: 0, imm: 0x0 },
        ends: false,
    },
    Golden {
        word: 0x9bd1_7d29,
        op: Op { kind: Kind::Umulh, a: 9, b: 9, c: 17, d: 0, e: 0, f: 0, g: 0, imm: 0x0 },
        ends: false,
    },
    Golden {
        word: 0x9b4e_7df0,
        op: Op { kind: Kind::Smulh, a: 16, b: 15, c: 14, d: 0, e: 0, f: 0, g: 0, imm: 0x0 },
        ends: false,
    },
    Golden {
        word: 0x9ad3_0af4,
        op: Op { kind: Kind::Udiv, a: 20, b: 23, c: 19, d: 0, e: 0, f: 0, g: 0, imm: 0x0 },
        ends: false,
    },
    Golden {
        word: 0x9ace_0df0,
        op: Op { kind: Kind::Sdiv, a: 16, b: 15, c: 14, d: 0, e: 0, f: 0, g: 0, imm: 0x0 },
        ends: false,
    },
    Golden {
        word: 0xdac0_114a,
        op: Op { kind: Kind::Rev1, a: 10, b: 10, c: 0, d: 4, e: 0, f: 0, g: 0, imm: 0x0 },
        ends: false,
    },
    Golden {
        word: 0xba1f_0000,
        op: Op { kind: Kind::Adc, a: 0, b: 0, c: 32, d: 0, e: 0, f: 0, g: 6, imm: 0x0 },
        ends: false,
    },
    Golden {
        word: 0x385f_f12a,
        op: Op { kind: Kind::Ldr8I, a: 10, b: 9, c: 0, d: 0, e: 0, f: 0, g: 0, imm: 0xffff_ffff_ffff_ffff },
        ends: false,
    },
    Golden {
        word: 0x7980_0108,
        op: Op { kind: Kind::Ldr16I, a: 8, b: 8, c: 0, d: 48, e: 0, f: 0, g: 0, imm: 0x0 },
        ends: false,
    },
    Golden {
        word: 0xb85f_c3a3,
        op: Op { kind: Kind::Ldr32I, a: 3, b: 29, c: 0, d: 0, e: 0, f: 0, g: 0, imm: 0xffff_ffff_ffff_fffc },
        ends: false,
    },
    Golden {
        word: 0xf942_2c63,
        op: Op { kind: Kind::Ldr64I, a: 3, b: 3, c: 0, d: 0, e: 0, f: 0, g: 0, imm: 0x458 },
        ends: false,
    },
    Golden {
        word: 0x3840_158e,
        op: Op { kind: Kind::Ldr8W, a: 14, b: 12, c: 0, d: 0, e: 0, f: 0, g: 0, imm: 0x1 },
        ends: false,
    },
    Golden {
        word: 0x7840_2d2c,
        op: Op { kind: Kind::Ldr16W, a: 12, b: 9, c: 0, d: 0, e: 0, f: 1, g: 0, imm: 0x2 },
        ends: false,
    },
    Golden {
        word: 0xb840_8441,
        op: Op { kind: Kind::Ldr32W, a: 1, b: 2, c: 0, d: 0, e: 0, f: 0, g: 0, imm: 0x8 },
        ends: false,
    },
    Golden {
        word: 0xf840_8688,
        op: Op { kind: Kind::Ldr64W, a: 8, b: 20, c: 0, d: 0, e: 0, f: 0, g: 0, imm: 0x8 },
        ends: false,
    },
    Golden {
        word: 0x3868_6a6a,
        op: Op { kind: Kind::Ldr8R, a: 10, b: 19, c: 8, d: 0, e: 0, f: 0, g: 0, imm: 0xffff_ffff_ffff_ffff },
        ends: false,
    },
    Golden {
        word: 0x786a_6928,
        op: Op { kind: Kind::Ldr16R, a: 8, b: 9, c: 10, d: 0, e: 0, f: 0, g: 0, imm: 0xffff_ffff_ffff_ffff },
        ends: false,
    },
    Golden {
        word: 0xb86a_697a,
        op: Op {
            kind: Kind::Ldr32R,
            a: 26,
            b: 11,
            c: 10,
            d: 0,
            e: 0,
            f: 0,
            g: 0,
            imm: 0xffff_ffff_ffff_ffff,
        },
        ends: false,
    },
    Golden {
        word: 0xf86b_690c,
        op: Op { kind: Kind::Ldr64R, a: 12, b: 8, c: 11, d: 0, e: 0, f: 0, g: 0, imm: 0xffff_ffff_ffff_ffff },
        ends: false,
    },
    Golden {
        word: 0x3900_011f,
        op: Op { kind: Kind::Str8I, a: 32, b: 8, c: 0, d: 0, e: 0, f: 0, g: 0, imm: 0x0 },
        ends: false,
    },
    Golden {
        word: 0x7900_0115,
        op: Op { kind: Kind::Str16I, a: 21, b: 8, c: 0, d: 0, e: 0, f: 0, g: 0, imm: 0x0 },
        ends: false,
    },
    Golden {
        word: 0xb81f_c3a8,
        op: Op { kind: Kind::Str32I, a: 8, b: 29, c: 0, d: 0, e: 0, f: 0, g: 0, imm: 0xffff_ffff_ffff_fffc },
        ends: false,
    },
    Golden {
        word: 0xf900_03e8,
        op: Op { kind: Kind::Str64I, a: 8, b: 31, c: 0, d: 0, e: 0, f: 0, g: 0, imm: 0x0 },
        ends: false,
    },
    Golden {
        word: 0x381f_ff8a,
        op: Op { kind: Kind::Str8W, a: 10, b: 28, c: 0, d: 0, e: 0, f: 1, g: 0, imm: 0xffff_ffff_ffff_ffff },
        ends: false,
    },
    Golden {
        word: 0x781f_e50c,
        op: Op { kind: Kind::Str16W, a: 12, b: 8, c: 0, d: 0, e: 0, f: 0, g: 0, imm: 0xffff_ffff_ffff_fffe },
        ends: false,
    },
    Golden {
        word: 0xb800_4760,
        op: Op { kind: Kind::Str32W, a: 0, b: 27, c: 0, d: 0, e: 0, f: 0, g: 0, imm: 0x4 },
        ends: false,
    },
    Golden {
        word: 0xf802_8ea8,
        op: Op { kind: Kind::Str64W, a: 8, b: 21, c: 0, d: 0, e: 0, f: 1, g: 0, imm: 0x28 },
        ends: false,
    },
    Golden {
        word: 0x3829_6808,
        op: Op { kind: Kind::Str8R, a: 8, b: 0, c: 9, d: 0, e: 0, f: 0, g: 0, imm: 0xffff_ffff_ffff_ffff },
        ends: false,
    },
    Golden {
        word: 0x7822_6820,
        op: Op { kind: Kind::Str16R, a: 0, b: 1, c: 2, d: 0, e: 0, f: 0, g: 0, imm: 0xffff_ffff_ffff_ffff },
        ends: false,
    },
    Golden {
        word: 0xb82a_796f,
        op: Op {
            kind: Kind::Str32R,
            a: 15,
            b: 11,
            c: 10,
            d: 0,
            e: 2,
            f: 0,
            g: 0,
            imm: 0xffff_ffff_ffff_ffff,
        },
        ends: false,
    },
    Golden {
        word: 0xf828_792a,
        op: Op { kind: Kind::Str64R, a: 10, b: 9, c: 8, d: 0, e: 3, f: 0, g: 0, imm: 0xffff_ffff_ffff_ffff },
        ends: false,
    },
    Golden {
        word: 0x2972_33ab,
        op: Op { kind: Kind::Ldp32, a: 11, b: 29, c: 12, d: 0, e: 1, f: 0, g: 0, imm: 0xffff_ffff_ffff_ff90 },
        ends: false,
    },
    Golden {
        word: 0xa941_9e86,
        op: Op { kind: Kind::Ldp64, a: 6, b: 20, c: 7, d: 0, e: 1, f: 0, g: 0, imm: 0x18 },
        ends: false,
    },
    Golden {
        word: 0x28c1_07e0,
        op: Op { kind: Kind::Ldp32W, a: 0, b: 31, c: 1, d: 0, e: 0, f: 0, g: 0, imm: 0x8 },
        ends: false,
    },
    Golden {
        word: 0xa8c2_57fe,
        op: Op { kind: Kind::Ldp64W, a: 30, b: 31, c: 21, d: 0, e: 0, f: 0, g: 0, imm: 0x20 },
        ends: false,
    },
    Golden {
        word: 0x2900_6668,
        op: Op { kind: Kind::Stp32, a: 8, b: 19, c: 25, d: 0, e: 1, f: 0, g: 0, imm: 0x0 },
        ends: false,
    },
    Golden {
        word: 0xa902_7bfd,
        op: Op { kind: Kind::Stp64, a: 29, b: 31, c: 30, d: 0, e: 1, f: 0, g: 0, imm: 0x20 },
        ends: false,
    },
    Golden {
        word: 0x29bf_2969,
        op: Op { kind: Kind::Stp32W, a: 9, b: 11, c: 10, d: 0, e: 1, f: 0, g: 0, imm: 0xffff_ffff_ffff_fff8 },
        ends: false,
    },
    Golden {
        word: 0xa9be_57fe,
        op: Op {
            kind: Kind::Stp64W,
            a: 30,
            b: 31,
            c: 21,
            d: 0,
            e: 1,
            f: 0,
            g: 0,
            imm: 0xffff_ffff_ffff_ffe0,
        },
        ends: false,
    },
    Golden {
        word: 0xfd40_0100,
        op: Op { kind: Kind::LdrV, a: 36, b: 8, c: 0, d: 3, e: 0, f: 0, g: 0, imm: 0x0 },
        ends: false,
    },
    Golden {
        word: 0x3dc0_0100,
        op: Op { kind: Kind::LdrQI, a: 36, b: 8, c: 0, d: 0, e: 0, f: 0, g: 0, imm: 0x0 },
        ends: false,
    },
    Golden {
        word: 0x3cc1_0540,
        op: Op { kind: Kind::LdrQW, a: 36, b: 10, c: 0, d: 0, e: 0, f: 0, g: 0, imm: 0x10 },
        ends: false,
    },
    Golden {
        word: 0x3ce8_5920,
        op: Op { kind: Kind::LdrQR, a: 36, b: 9, c: 8, d: 0, e: 32, f: 28, g: 0, imm: 0xf_ffff_fff0 },
        ends: false,
    },
    Golden {
        word: 0x3d80_07e0,
        op: Op { kind: Kind::StrQI, a: 36, b: 31, c: 0, d: 0, e: 0, f: 0, g: 0, imm: 0x10 },
        ends: false,
    },
    Golden {
        word: 0x3c9f_0fe0,
        op: Op { kind: Kind::StrQW, a: 36, b: 31, c: 0, d: 0, e: 0, f: 1, g: 0, imm: 0xffff_ffff_ffff_fff0 },
        ends: false,
    },
    Golden {
        word: 0x3ca8_6800,
        op: Op { kind: Kind::StrQR, a: 36, b: 0, c: 8, d: 0, e: 0, f: 0, g: 0, imm: 0xffff_ffff_ffff_ffff },
        ends: false,
    },
    Golden {
        word: 0xad47_07e0,
        op: Op { kind: Kind::LdpQ, a: 36, b: 31, c: 38, d: 0, e: 1, f: 0, g: 0, imm: 0xe0 },
        ends: false,
    },
    Golden {
        word: 0xacc1_07e0,
        op: Op { kind: Kind::LdpQW, a: 36, b: 31, c: 38, d: 0, e: 0, f: 0, g: 0, imm: 0x20 },
        ends: false,
    },
    Golden {
        word: 0xad00_07e0,
        op: Op { kind: Kind::StpQ, a: 36, b: 31, c: 38, d: 0, e: 1, f: 0, g: 0, imm: 0x0 },
        ends: false,
    },
    Golden {
        word: 0xad80_8520,
        op: Op { kind: Kind::StpQW, a: 36, b: 9, c: 38, d: 0, e: 1, f: 0, g: 0, imm: 0x10 },
        ends: false,
    },
    Golden {
        word: 0x5400_0081,
        op: Op { kind: Kind::Bcond, a: 0, b: 0, c: 0, d: 15, e: 15, f: 0, g: 0, imm: 0x1_0010 },
        ends: true,
    },
    Golden {
        word: 0x35ff_ff8a,
        op: Op { kind: Kind::Cbz, a: 10, b: 0, c: 0, d: 1, e: 32, f: 0, g: 0, imm: 0xfff0 },
        ends: true,
    },
    Golden {
        word: 0x3600_0249,
        op: Op { kind: Kind::Tbz, a: 9, b: 0, c: 0, d: 0, e: 0, f: 0, g: 0, imm: 0x1_0048 },
        ends: true,
    },
    Golden {
        word: 0x1400_0001,
        op: Op { kind: Kind::B, a: 0, b: 0, c: 0, d: 0, e: 0, f: 0, g: 0, imm: 0x1_0004 },
        ends: true,
    },
    Golden {
        word: 0x9400_0538,
        op: Op { kind: Kind::Bl, a: 0, b: 0, c: 0, d: 0, e: 0, f: 0, g: 0, imm: 0x1_14e0 },
        ends: true,
    },
    Golden {
        word: 0xd65f_03c0,
        op: Op { kind: Kind::Br, a: 0, b: 30, c: 0, d: 1, e: 0, f: 0, g: 0, imm: 0x0 },
        ends: true,
    },
    Golden {
        word: 0xd63f_0260,
        op: Op { kind: Kind::Blr, a: 0, b: 19, c: 0, d: 0, e: 0, f: 0, g: 0, imm: 0x0 },
        ends: true,
    },
    Golden {
        word: 0xd503_3fdf,
        op: Op { kind: Kind::Generic, a: 0, b: 0, c: 0, d: 223, e: 63, f: 3, g: 213, imm: 0x1_0000 },
        ends: true,
    },
];

pub struct ZeroLoad {
    pub word: u32,
    pub op: Op,
}

pub const ZERO_LOADS: [ZeroLoad; 5] = [
    ZeroLoad {
        word: 0xa8c1_7bff,
        op: Op { kind: Kind::Ldp64W, a: 32, b: 31, c: 30, d: 0, e: 0, f: 0, g: 0, imm: 0x10 },
    },
    ZeroLoad {
        word: 0xa940_07ff,
        op: Op { kind: Kind::Ldp64, a: 32, b: 31, c: 1, d: 0, e: 1, f: 0, g: 0, imm: 0x0 },
    },
    ZeroLoad {
        word: 0xf940_001f,
        op: Op { kind: Kind::Ldr64I, a: 32, b: 0, c: 0, d: 0, e: 0, f: 0, g: 0, imm: 0x0 },
    },
    ZeroLoad {
        word: 0xb86a_681f,
        op: Op { kind: Kind::Ldr32R, a: 32, b: 0, c: 10, d: 0, e: 0, f: 0, g: 0, imm: 0xffff_ffff_ffff_ffff },
    },
    ZeroLoad {
        word: 0x1800_001f,
        op: Op { kind: Kind::Ldr32I, a: 32, b: 32, c: 0, d: 0, e: 0, f: 0, g: 0, imm: 0x1_0000 },
    },
];
