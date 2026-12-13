use std::collections::HashMap;

const WORDS_PER_FORMAT: usize = 4;
const PIXEL_BYTES: u32 = 4;
const DIRECT: ByteOrder = ByteOrder { blue: 0, green: 1, red: 2 };

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ByteOrder {
    pub blue: u8,
    pub green: u8,
    pub red: u8,
}

impl ByteOrder {
    #[must_use]
    pub fn is_direct(self) -> bool {
        self == DIRECT
    }
}

#[derive(Debug, Clone, Default)]
pub struct Formats {
    orders: HashMap<u32, ByteOrder>,
}

impl Formats {
    #[must_use]
    pub fn from_words(words: &[u32]) -> Self {
        let orders = words
            .as_chunks::<WORDS_PER_FORMAT>()
            .0
            .iter()
            .filter_map(|[format, blue, green, red]| {
                let byte = |offset: &u32| {
                    Some(*offset)
                        .filter(|offset| *offset < PIXEL_BYTES)
                        .and_then(|offset| u8::try_from(offset).ok())
                };
                Some((*format, ByteOrder { blue: byte(blue)?, green: byte(green)?, red: byte(red)? }))
            })
            .collect();
        Self { orders }
    }

    #[must_use]
    pub fn order(&self, format: u32) -> Option<ByteOrder> {
        self.orders.get(&format).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_formats_as_a_format_and_its_blue_green_red_offsets() {
        let formats = Formats::from_words(&[2, 0, 1, 2, 67, 2, 1, 0, 9]);
        assert_eq!(formats.order(2), Some(DIRECT));
        assert_eq!(formats.order(67), Some(ByteOrder { blue: 2, green: 1, red: 0 }));
        assert_eq!(formats.order(9), None);
        assert!(formats.order(2).is_some_and(ByteOrder::is_direct));
        assert!(!formats.order(67).is_some_and(ByteOrder::is_direct));
    }

    #[test]
    fn ignores_an_offset_that_is_outside_a_pixel() {
        assert_eq!(Formats::from_words(&[5, 0, 1, 4]).order(5), None);
        assert_eq!(Formats::from_words(&[6, 0, 1, 256]).order(6), None);
    }
}
