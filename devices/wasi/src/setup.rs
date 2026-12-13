use crate::arguments::Arguments;
use crate::catalog::Catalog;
use crate::memory::{U32_BYTES, U64_BYTES, index, le_u32, le_u64};

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SetupError {
    #[error("the setup data is incomplete")]
    Truncated,
}

struct Reader<'a> {
    rest: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take(&mut self, length: usize) -> Result<&'a [u8], SetupError> {
        if self.rest.len() < length {
            return Err(SetupError::Truncated);
        }
        let (head, tail) = self.rest.split_at(length);
        self.rest = tail;
        Ok(head)
    }

    fn word(&mut self) -> Result<u32, SetupError> {
        Ok(le_u32(self.take(U32_BYTES)?, 0))
    }

    fn long(&mut self) -> Result<u64, SetupError> {
        Ok(le_u64(self.take(U64_BYTES)?, 0))
    }

    fn block(&mut self) -> Result<&'a [u8], SetupError> {
        let length = self.word()?;
        self.take(index(length))
    }
}

pub fn decode(bytes: &[u8]) -> Result<(Arguments, Catalog), SetupError> {
    let mut reader = Reader { rest: bytes };
    let mut arguments = Arguments::default();
    for _ in 0..reader.word()? {
        arguments.push(reader.block()?.to_vec());
    }
    let mut catalog = Catalog::default();
    for _ in 0..reader.word()? {
        let name = reader.block()?;
        catalog.push(name, reader.long()?);
    }
    Ok((arguments, catalog))
}

fn put_word(bytes: &mut Vec<u8>, value: usize) {
    bytes.extend_from_slice(&u32::try_from(value).unwrap_or(u32::MAX).to_le_bytes());
}

#[must_use]
pub fn encode(arguments: &[&str], files: &[(&str, u64)]) -> Vec<u8> {
    let mut bytes = Vec::new();
    put_word(&mut bytes, arguments.len());
    for argument in arguments {
        put_word(&mut bytes, argument.len() + 1);
        bytes.extend_from_slice(argument.as_bytes());
        bytes.push(0);
    }
    put_word(&mut bytes, files.len());
    for (name, length) in files {
        put_word(&mut bytes, name.len());
        bytes.extend_from_slice(name.as_bytes());
        bytes.extend_from_slice(&length.to_le_bytes());
    }
    bytes
}
