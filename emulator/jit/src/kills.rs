use kwemu_decode::{Kind, Op};

use crate::dispatch::{Family, Generics, family, usage};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Kills {
    pub x: u32,
    pub flags: bool,
}

impl Kills {
    pub const NONE: Self = Self { x: 0, flags: false };
}

const fn cannot_leave(op: &Op) -> bool {
    match family(op.kind) {
        Family::Alu | Family::Bits => true,
        Family::Branch => matches!(op.kind, Kind::BF | Kind::BlF),
        Family::Mem | Family::Generic => false,
    }
}

#[must_use]
pub fn entry_kills(g: &Generics, ops: &[Op]) -> Kills {
    let mut read = 0_u32;
    let mut flags_read = false;
    let mut kills = Kills::NONE;
    for op in ops.iter().take_while(|op| cannot_leave(op)) {
        let used = usage(g, op);
        read |= used.read;
        kills.x |= used.write & !read;
        flags_read |= used.flags_read;
        kills.flags |= used.flags_write && !flags_read;
    }
    kills
}
