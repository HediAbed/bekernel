use crate::ImageError;

const PAYLOAD_MASK: u8 = 0x7f;
const CONTINUATION_FLAG: u8 = 0x80;
const SIGN_FLAG: u8 = 0x40;
const LEB_PAYLOAD_BITS: u32 = 7;
const ZIGZAG_SIGN_BIT: u64 = 1;
const ZIGZAG_SHIFT: u32 = 1;

#[derive(Debug)]
pub struct ByteReader<'a> {
    bytes: &'a [u8],
    position: usize,
    truncated: &'static str,
}

fn truncated(message: &'static str) -> ImageError {
    ImageError::Format(message.to_owned())
}

impl<'a> ByteReader<'a> {
    #[must_use]
    pub fn new(bytes: &'a [u8], truncated: &'static str, position: usize) -> Self {
        Self { bytes, position, truncated }
    }

    #[must_use]
    pub fn position(&self) -> usize {
        self.position
    }

    pub fn set_position(&mut self, position: usize) {
        self.position = position;
    }

    #[must_use]
    pub fn peek(&self) -> Option<u8> {
        self.bytes.get(self.position).copied()
    }

    pub fn u8(&mut self) -> Result<u8, ImageError> {
        let byte = self.peek().ok_or_else(|| truncated(self.truncated))?;
        self.position += 1;
        Ok(byte)
    }

    pub fn skip(&mut self, count: usize) {
        self.position += count;
    }

    pub fn take(&mut self, count: usize) -> Result<&'a [u8], ImageError> {
        let end = self.position.checked_add(count).filter(|end| *end <= self.bytes.len());
        let end = end.ok_or_else(|| truncated(self.truncated))?;
        let taken = &self.bytes[self.position..end];
        self.position = end;
        Ok(taken)
    }

    #[must_use]
    pub fn rest(&self) -> &'a [u8] {
        self.bytes.get(self.position..).unwrap_or_default()
    }

    pub fn uleb(&mut self) -> Result<u64, ImageError> {
        let mut value: u64 = 0;
        let mut shift = 0;
        loop {
            let byte = self.u8()?;
            value |= u64::from(byte & PAYLOAD_MASK).checked_shl(shift).unwrap_or(0);
            shift += LEB_PAYLOAD_BITS;
            if byte & CONTINUATION_FLAG == 0 {
                return Ok(value);
            }
        }
    }

    pub fn uleb_usize(&mut self) -> Result<usize, ImageError> {
        usize::try_from(self.uleb()?).map_err(|_| truncated(self.truncated))
    }

    pub fn zigzag(&mut self) -> Result<i64, ImageError> {
        let value = self.uleb()?;
        let magnitude = i64::try_from(value >> ZIGZAG_SHIFT).map_err(|_| truncated(self.truncated))?;
        Ok(if value & ZIGZAG_SIGN_BIT == 1 { -magnitude - 1 } else { magnitude })
    }

    pub fn sleb(&mut self) -> Result<i64, ImageError> {
        let mut value: i128 = 0;
        let mut shift = 0;
        loop {
            let byte = self.u8()?;
            value |= i128::from(byte & PAYLOAD_MASK) << shift;
            shift += LEB_PAYLOAD_BITS;
            if byte & CONTINUATION_FLAG == 0 {
                if byte & SIGN_FLAG != 0 {
                    value -= 1_i128 << shift;
                }
                return i64::try_from(value).map_err(|_| truncated(self.truncated));
            }
        }
    }
}

#[derive(Default, Debug)]
pub struct ByteWriter {
    bytes: Vec<u8>,
}

impl ByteWriter {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    pub fn reset(&mut self) {
        self.bytes.clear();
    }

    #[must_use]
    pub fn written(&self) -> &[u8] {
        &self.bytes
    }

    #[must_use]
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    pub fn append(&mut self, data: &[u8]) {
        self.bytes.extend_from_slice(data);
    }

    pub fn uleb(&mut self, value: u64) {
        let mut rest = value;
        loop {
            let byte = rest.to_le_bytes()[0] & PAYLOAD_MASK;
            rest >>= LEB_PAYLOAD_BITS;
            if rest == 0 {
                self.bytes.push(byte);
                return;
            }
            self.bytes.push(byte | CONTINUATION_FLAG);
        }
    }

    pub fn sleb(&mut self, value: i64) {
        let mut rest = value;
        loop {
            let byte = rest.to_le_bytes()[0] & PAYLOAD_MASK;
            rest >>= LEB_PAYLOAD_BITS;
            let done = (rest == 0 && byte & SIGN_FLAG == 0) || (rest == -1 && byte & SIGN_FLAG != 0);
            if done {
                self.bytes.push(byte);
                return;
            }
            self.bytes.push(byte | CONTINUATION_FLAG);
        }
    }

    pub fn zigzag(&mut self, value: i64) {
        let doubled = value.unsigned_abs() << ZIGZAG_SHIFT;
        self.uleb(if value < 0 { doubled - 1 } else { doubled });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MESSAGE: &str = "truncated";

    fn written(write: impl FnOnce(&mut ByteWriter)) -> Vec<u8> {
        let mut writer = ByteWriter::new();
        write(&mut writer);
        writer.into_bytes()
    }

    #[test]
    fn unsigned_numbers_round_trip_through_their_shortest_encoding() {
        for value in [0_u64, 1, 127, 128, 16_383, 16_384, 0xffff_ffff, 1 << 40] {
            let bytes = written(|writer| writer.uleb(value));
            assert_eq!(ByteReader::new(&bytes, MESSAGE, 0).uleb().unwrap(), value);
        }
        assert_eq!(written(|writer| writer.uleb(624_485)), [0xe5, 0x8e, 0x26]);
    }

    #[test]
    fn signed_numbers_round_trip_through_their_shortest_encoding() {
        for value in [0_i64, 1, -1, 63, 64, -64, -65, 0x7fff_ffff, -0x8000_0000, i64::MAX, i64::MIN] {
            let bytes = written(|writer| writer.sleb(value));
            assert_eq!(ByteReader::new(&bytes, MESSAGE, 0).sleb().unwrap(), value);
        }
        assert_eq!(written(|writer| writer.sleb(-123_456)), [0xc0, 0xbb, 0x78]);
    }

    #[test]
    fn zigzag_maps_odd_numbers_to_negative_ones_and_back() {
        let bytes =
            written(|writer| [0_i64, -1, 1, -2, 300, -301].iter().for_each(|value| writer.zigzag(*value)));
        assert_eq!(&bytes[..4], [0, 1, 2, 3]);
        let mut reader = ByteReader::new(&bytes, MESSAGE, 0);
        let decoded: Vec<i64> = (0..6).map(|_| reader.zigzag().unwrap()).collect();
        assert_eq!(decoded, [0, -1, 1, -2, 300, -301]);
    }

    #[test]
    fn a_read_past_the_end_names_what_was_truncated() {
        let error = ByteReader::new(&[0x80], MESSAGE, 0).uleb().unwrap_err();
        assert!(error.to_string().contains(MESSAGE), "{error}");
        assert!(ByteReader::new(&[1, 2], MESSAGE, 0).take(3).is_err());
    }
}
