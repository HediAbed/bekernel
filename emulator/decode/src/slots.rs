use kwemu_state::field::{LOW_WORD_MASK, low_byte};

pub use kwemu_state::frame::{TPIDR_SLOT, ZR_SLOT, vector_slot};

pub const WORD_SIZE: u8 = 32;
pub const SP_OR_ZR_REGISTER: u32 = 31;

pub const fn zero_form(register: u32) -> u8 {
    if register == SP_OR_ZR_REGISTER { ZR_SLOT } else { low_byte(register) }
}

pub const fn stack_form(register: u32) -> u8 {
    low_byte(register)
}

pub const fn word_size(is_64_bit: bool) -> u8 {
    if is_64_bit { 0 } else { WORD_SIZE }
}

pub const fn data_mask(is_64_bit: bool) -> u64 {
    if is_64_bit { u64::MAX } else { LOW_WORD_MASK }
}

pub const fn is_stack_or_zero(register: u32) -> bool {
    register == SP_OR_ZR_REGISTER
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAST_REGISTER: u32 = 30;
    const VECTOR_FIVE: u32 = 5;
    const VECTOR_FIVE_SLOT: u8 = 46;

    #[test]
    fn register_thirty_one_is_the_stack_pointer_or_the_zero_register() {
        assert_eq!(stack_form(SP_OR_ZR_REGISTER), low_byte(SP_OR_ZR_REGISTER));
        assert_eq!(zero_form(SP_OR_ZR_REGISTER), ZR_SLOT);
        assert_eq!(zero_form(LAST_REGISTER), u8::try_from(LAST_REGISTER).unwrap());
    }

    #[test]
    fn vector_registers_take_two_slots_each() {
        assert_eq!(vector_slot(0), 36);
        assert_eq!(vector_slot(VECTOR_FIVE), VECTOR_FIVE_SLOT);
    }
}
