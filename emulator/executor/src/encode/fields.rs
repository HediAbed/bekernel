use kwemu_state::field::Field;

pub const SF: Field = Field::new(31, 31);
pub const SUBTRACT: Field = Field::new(30, 30);
pub const SET_FLAGS: Field = Field::new(29, 29);
pub const OPC: Field = Field::new(30, 29);
pub const RD: Field = Field::new(4, 0);
pub const RT: Field = RD;
pub const RN: Field = Field::new(9, 5);
pub const RM: Field = Field::new(20, 16);
pub const RA: Field = Field::new(14, 10);
pub const RT2: Field = RA;
pub const RS: Field = RM;
pub const CONDITION: Field = Field::new(15, 12);
pub const SIZE: Field = Field::new(31, 30);
pub const VECTOR_FLAG: Field = Field::new(26, 26);
pub const IMMR: Field = Field::new(21, 16);
pub const IMMS: Field = Field::new(15, 10);

pub const MAX_REGISTER: u32 = 31;
pub const ZERO_REGISTER: u32 = 31;
pub const STACK_POINTER: u32 = 31;
pub const LINK_REGISTER: u32 = 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Regs {
    pub rd: u32,
    pub rn: u32,
    pub rm: u32,
}

impl Regs {
    #[must_use]
    pub const fn new(rd: u32, rn: u32, rm: u32) -> Self {
        Self { rd, rn, rm }
    }

    #[must_use]
    pub const fn two(rd: u32, rn: u32) -> Self {
        Self { rd, rn, rm: 0 }
    }
}
