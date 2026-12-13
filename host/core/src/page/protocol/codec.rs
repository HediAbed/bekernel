use std::string::FromUtf8Error;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum DecodeError {
    #[error("the message does not contain its {0}")]
    Short(&'static str),
    #[error("the message has the unknown type {0}")]
    Kind(u32),
    #[error("the message contains the unknown code {0} for its {1}")]
    Code(u32, &'static str),
    #[error("the message text is not UTF-8: {0}")]
    Text(#[from] FromUtf8Error),
    #[error("the message does not contain the object {0}")]
    Object(usize),
}

const ABSENT: u8 = 0;
const PRESENT: u8 = 1;

#[derive(Debug, Default)]
pub struct Encoder {
    bytes: Vec<u8>,
}

impl Encoder {
    #[must_use]
    pub fn finish(self) -> Vec<u8> {
        self.bytes
    }

    pub fn flag(&mut self, value: bool) -> &mut Self {
        self.bytes.push(if value { PRESENT } else { ABSENT });
        self
    }

    pub fn byte(&mut self, value: u8) -> &mut Self {
        self.bytes.push(value);
        self
    }

    pub fn word(&mut self, value: u32) -> &mut Self {
        self.bytes.extend_from_slice(&value.to_le_bytes());
        self
    }

    pub fn signed(&mut self, value: i32) -> &mut Self {
        self.bytes.extend_from_slice(&value.to_le_bytes());
        self
    }

    pub fn long(&mut self, value: u64) -> &mut Self {
        self.bytes.extend_from_slice(&value.to_le_bytes());
        self
    }

    pub fn real(&mut self, value: f64) -> &mut Self {
        self.bytes.extend_from_slice(&value.to_le_bytes());
        self
    }

    pub fn optional_real(&mut self, value: Option<f64>) -> &mut Self {
        self.flag(value.is_some());
        self.real(value.unwrap_or_default())
    }

    pub fn optional_signed(&mut self, value: Option<i32>) -> &mut Self {
        self.flag(value.is_some());
        self.signed(value.unwrap_or_default())
    }

    pub fn text(&mut self, value: &str) -> &mut Self {
        self.word(u32::try_from(value.len()).unwrap_or(u32::MAX));
        self.bytes.extend_from_slice(value.as_bytes());
        self
    }

    pub fn raw(&mut self, value: &[u8]) -> &mut Self {
        self.bytes.extend_from_slice(value);
        self
    }

    pub fn texts(&mut self, values: &[String]) -> &mut Self {
        self.word(u32::try_from(values.len()).unwrap_or(u32::MAX));
        for value in values {
            self.text(value);
        }
        self
    }

    pub fn words(&mut self, values: &[u32]) -> &mut Self {
        self.word(u32::try_from(values.len()).unwrap_or(u32::MAX));
        for value in values {
            self.word(*value);
        }
        self
    }
}

#[derive(Debug)]
pub struct Decoder<'a> {
    bytes: &'a [u8],
}

impl<'a> Decoder<'a> {
    #[must_use]
    pub const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    pub fn rest(&mut self) -> &'a [u8] {
        std::mem::take(&mut self.bytes)
    }

    fn take(&mut self, count: usize, what: &'static str) -> Result<&'a [u8], DecodeError> {
        if self.bytes.len() < count {
            return Err(DecodeError::Short(what));
        }
        let (head, tail) = self.bytes.split_at(count);
        self.bytes = tail;
        Ok(head)
    }

    fn array<const N: usize>(&mut self, what: &'static str) -> Result<[u8; N], DecodeError> {
        self.take(N, what)?.try_into().map_err(|_| DecodeError::Short(what))
    }

    pub fn flag(&mut self, what: &'static str) -> Result<bool, DecodeError> {
        Ok(self.byte(what)? != ABSENT)
    }

    pub fn byte(&mut self, what: &'static str) -> Result<u8, DecodeError> {
        Ok(self.array::<1>(what)?[0])
    }

    pub fn word(&mut self, what: &'static str) -> Result<u32, DecodeError> {
        Ok(u32::from_le_bytes(self.array(what)?))
    }

    pub fn signed(&mut self, what: &'static str) -> Result<i32, DecodeError> {
        Ok(i32::from_le_bytes(self.array(what)?))
    }

    pub fn long(&mut self, what: &'static str) -> Result<u64, DecodeError> {
        Ok(u64::from_le_bytes(self.array(what)?))
    }

    pub fn real(&mut self, what: &'static str) -> Result<f64, DecodeError> {
        Ok(f64::from_le_bytes(self.array(what)?))
    }

    pub fn optional_real(&mut self, what: &'static str) -> Result<Option<f64>, DecodeError> {
        let present = self.flag(what)?;
        let value = self.real(what)?;
        Ok(present.then_some(value))
    }

    pub fn optional_signed(&mut self, what: &'static str) -> Result<Option<i32>, DecodeError> {
        let present = self.flag(what)?;
        let value = self.signed(what)?;
        Ok(present.then_some(value))
    }

    pub fn text(&mut self, what: &'static str) -> Result<String, DecodeError> {
        let length = usize::try_from(self.word(what)?).unwrap_or(usize::MAX);
        Ok(String::from_utf8(self.take(length, what)?.to_vec())?)
    }

    pub fn texts(&mut self, what: &'static str) -> Result<Vec<String>, DecodeError> {
        let count = self.word(what)?;
        (0..count).map(|_| self.text(what)).collect()
    }

    pub fn words(&mut self, what: &'static str) -> Result<Vec<u32>, DecodeError> {
        let count = self.word(what)?;
        (0..count).map(|_| self.word(what)).collect()
    }
}
