use kwemu_jit::module::{CAP_AVAILABLE, CAP_MEM32, CAP_SHARED, CAP_SIMD, CAP_TABLE, CAP_TAIL};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools)]
pub struct Caps {
    pub table: bool,
    pub shared: bool,
    pub simd: bool,
    pub tail: bool,
}

impl Caps {
    pub const ALL: [Self; 12] = [
        Self { table: false, shared: false, simd: false, tail: false },
        Self { table: true, shared: false, simd: false, tail: false },
        Self { table: false, shared: true, simd: false, tail: false },
        Self { table: true, shared: true, simd: false, tail: false },
        Self { table: false, shared: false, simd: true, tail: false },
        Self { table: true, shared: false, simd: true, tail: false },
        Self { table: false, shared: true, simd: true, tail: false },
        Self { table: true, shared: true, simd: true, tail: false },
        Self { table: true, shared: false, simd: false, tail: true },
        Self { table: true, shared: true, simd: false, tail: true },
        Self { table: true, shared: false, simd: true, tail: true },
        Self { table: true, shared: true, simd: true, tail: true },
    ];

    pub const PRODUCTION: Self = Self { table: true, shared: false, simd: true, tail: true };

    #[must_use]
    pub const fn bits(self) -> u32 {
        let mut bits = CAP_AVAILABLE | CAP_MEM32;
        if self.table {
            bits |= CAP_TABLE;
        }
        if self.shared {
            bits |= CAP_SHARED;
        }
        if self.simd {
            bits |= CAP_SIMD;
        }
        if self.tail {
            bits |= CAP_TAIL;
        }
        bits
    }
}
