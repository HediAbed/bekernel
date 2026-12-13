use kwemu_exec::shared::aes::{inverse_mix_columns, inverse_sub_bytes, mix_columns, sub_bytes};
use kwemu_mmu::AesTab;
use kwemu_mmu::types::AES_TABLE_ENTRIES;

fn low_byte(value: u128) -> u8 {
    let [byte, ..] = value.to_le_bytes();
    byte
}

fn low_column(value: u128) -> u32 {
    let [first, second, third, fourth, ..] = value.to_le_bytes();
    u32::from_le_bytes([first, second, third, fourth])
}

pub fn fill_aes(tab: &mut AesTab) {
    for index in 0..AES_TABLE_ENTRIES {
        let value = u8::try_from(index).unwrap_or(0);
        let sbox = low_byte(sub_bytes(u128::from(value)));
        let inverse = low_byte(inverse_sub_bytes(u128::from(value)));
        tab.te[index] = low_column(mix_columns(u128::from(sbox)));
        tab.td[index] = low_column(inverse_mix_columns(u128::from(inverse)));
        tab.im[index] = low_column(inverse_mix_columns(u128::from(value)));
        tab.s[index] = sbox;
        tab.is[index] = inverse;
        tab.mc[index] = low_column(mix_columns(u128::from(value)));
    }
}

#[cfg(test)]
mod tests {
    use std::boxed::Box;

    use super::*;

    const SBOX_OF_ZERO: u8 = 0x63;
    const SBOX_OF_ONE: u8 = 0x7c;
    const TE_OF_ZERO: u32 = 0xa563_63c6;
    const MC_OF_ONE: u32 = 0x0301_0102;

    fn filled() -> Box<AesTab> {
        let mut tab = Box::new(AesTab {
            te: [0; AES_TABLE_ENTRIES],
            td: [0; AES_TABLE_ENTRIES],
            im: [0; AES_TABLE_ENTRIES],
            s: [0; AES_TABLE_ENTRIES],
            is: [0; AES_TABLE_ENTRIES],
            mc: [0; AES_TABLE_ENTRIES],
        });
        fill_aes(&mut tab);
        tab
    }

    #[test]
    fn the_substitution_boxes_are_the_aes_ones_and_inverse_of_each_other() {
        let tab = filled();
        assert_eq!((tab.s[0], tab.s[1]), (SBOX_OF_ZERO, SBOX_OF_ONE));
        for index in 0..AES_TABLE_ENTRIES {
            assert_eq!(usize::from(tab.is[usize::from(tab.s[index])]), index);
        }
    }

    #[test]
    fn the_column_tables_start_from_known_vectors_and_undo_each_other() {
        let tab = filled();
        assert_eq!(tab.te[0], TE_OF_ZERO);
        assert_eq!(tab.mc[1], MC_OF_ONE);
        for index in 0..AES_TABLE_ENTRIES {
            let value = u32::try_from(index).unwrap();
            assert_eq!(low_column(inverse_mix_columns(u128::from(tab.te[index]))), u32::from(tab.s[index]));
            assert_eq!(low_column(inverse_mix_columns(u128::from(tab.mc[index]))), value);
            assert_eq!(low_column(mix_columns(u128::from(tab.im[index]))), value);
            assert_eq!(low_column(mix_columns(u128::from(tab.td[index]))), u32::from(tab.is[index]));
        }
    }
}
