use std::io::{self, Read};

use device_kit::errno as kit;

pub const HEADER_BYTES: usize = 7;
pub const MAX_MESSAGE_SIZE: usize = 128 * 1024;
pub const MIN_MESSAGE_SIZE: usize = 4096;
const SIZE_BYTES: usize = 4;
const TYPE_AT: usize = 4;
const TAG_AT: usize = 5;
pub const RLERROR: u8 = 7;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Qid {
    pub kind: u8,
    pub version: u32,
    pub path: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Errno(pub i64);

pub const ENOENT: Errno = Errno(kit::ENOENT);
pub const EIO: Errno = Errno(kit::EIO);
pub const EBADF: Errno = Errno(kit::EBADF);
pub const EMFILE: Errno = Errno(kit::EMFILE);
pub const EEXIST: Errno = Errno(kit::EEXIST);
pub const ENOTDIR: Errno = Errno(kit::ENOTDIR);
pub const EISDIR: Errno = Errno(kit::EISDIR);
pub const EINVAL: Errno = Errno(kit::EINVAL);
pub const EROFS: Errno = Errno(kit::EROFS);
pub const ENAMETOOLONG: Errno = Errno(kit::ENAMETOOLONG);
pub const EPROTO: Errno = Errno(kit::EPROTO);
pub const EILSEQ: Errno = Errno(kit::EILSEQ);
pub const EOPNOTSUPP: Errno = Errno(kit::EOPNOTSUPP);
pub const EBUSY: Errno = Errno(kit::EBUSY);
pub const EPERM: Errno = Errno(kit::EPERM);

impl From<io::Error> for Errno {
    fn from(error: io::Error) -> Self {
        error.raw_os_error().map_or(EIO, |code| Errno(i64::from(code)))
    }
}

impl From<rustix::io::Errno> for Errno {
    fn from(error: rustix::io::Errno) -> Self {
        Errno(i64::from(error.raw_os_error()))
    }
}

#[derive(Debug)]
pub struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    #[must_use]
    pub fn new(frame: &'a [u8]) -> Self {
        Self { bytes: frame, at: HEADER_BYTES }
    }

    pub fn bytes(&mut self, count: usize) -> Result<&'a [u8], Errno> {
        let end = self.at.checked_add(count).filter(|end| *end <= self.bytes.len()).ok_or(EPROTO)?;
        let taken = &self.bytes[self.at..end];
        self.at = end;
        Ok(taken)
    }

    pub fn u16(&mut self) -> Result<u16, Errno> {
        Ok(u16::from_le_bytes(host_core::bytes::array_at(self.bytes(size_of::<u16>())?, 0)))
    }

    pub fn u32(&mut self) -> Result<u32, Errno> {
        Ok(u32::from_le_bytes(host_core::bytes::array_at(self.bytes(size_of::<u32>())?, 0)))
    }

    pub fn u64(&mut self) -> Result<u64, Errno> {
        Ok(u64::from_le_bytes(host_core::bytes::array_at(self.bytes(size_of::<u64>())?, 0)))
    }

    pub fn text(&mut self) -> Result<String, Errno> {
        let length = usize::from(self.u16()?);
        Ok(String::from_utf8_lossy(self.bytes(length)?).into_owned())
    }

    pub fn name(&mut self) -> Result<String, Errno> {
        let length = usize::from(self.u16()?);
        String::from_utf8(self.bytes(length)?.to_vec()).map_err(|_| EILSEQ)
    }
}

#[must_use]
pub fn frame_type(frame: &[u8]) -> u8 {
    frame[TYPE_AT]
}

#[must_use]
pub fn frame_tag(frame: &[u8]) -> u16 {
    u16::from_le_bytes([frame[TAG_AT], frame[TAG_AT + 1]])
}

#[derive(Debug, Default)]
pub struct Writer {
    bytes: Vec<u8>,
}

impl Writer {
    #[must_use]
    pub fn new() -> Self {
        Self { bytes: vec![0; HEADER_BYTES] }
    }

    pub fn u8(&mut self, value: u8) -> &mut Self {
        self.bytes.push(value);
        self
    }

    pub fn u16(&mut self, value: u16) -> &mut Self {
        self.bytes.extend_from_slice(&value.to_le_bytes());
        self
    }

    pub fn u32(&mut self, value: u32) -> &mut Self {
        self.bytes.extend_from_slice(&value.to_le_bytes());
        self
    }

    pub fn u64(&mut self, value: u64) -> &mut Self {
        self.bytes.extend_from_slice(&value.to_le_bytes());
        self
    }

    pub fn text(&mut self, text: &str) -> &mut Self {
        let length = u16::try_from(text.len()).unwrap_or(u16::MAX);
        self.u16(length);
        self.bytes.extend_from_slice(&text.as_bytes()[..usize::from(length)]);
        self
    }

    pub fn data(&mut self, data: &[u8]) -> &mut Self {
        self.bytes.extend_from_slice(data);
        self
    }

    pub fn qid(&mut self, qid: Qid) -> &mut Self {
        self.u8(qid.kind).u32(qid.version).u64(qid.path)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn truncate_to(&mut self, length: usize) {
        self.bytes.truncate(length);
    }

    #[must_use]
    pub fn body(&self) -> &[u8] {
        &self.bytes[HEADER_BYTES..]
    }

    #[must_use]
    pub fn finish(mut self, kind: u8, tag: u16) -> Vec<u8> {
        let size = u32::try_from(self.bytes.len()).unwrap_or(u32::MAX);
        self.bytes[..SIZE_BYTES].copy_from_slice(&size.to_le_bytes());
        self.bytes[TYPE_AT] = kind;
        self.bytes[TAG_AT..TAG_AT + size_of::<u16>()].copy_from_slice(&tag.to_le_bytes());
        self.bytes
    }
}

#[must_use]
pub fn error_reply(tag: u16, errno: Errno) -> Vec<u8> {
    let mut writer = Writer::new();
    writer.u32(u32::try_from(errno.0).unwrap_or_default());
    writer.finish(RLERROR, tag)
}

pub fn read_frame(source: &mut impl Read, limit: usize) -> io::Result<Option<Vec<u8>>> {
    let mut size = [0_u8; SIZE_BYTES];
    match source.read(&mut size[..1])? {
        0 => return Ok(None),
        _ => source.read_exact(&mut size[1..])?,
    }
    let total = usize::try_from(u32::from_le_bytes(size)).unwrap_or(usize::MAX);
    if !(HEADER_BYTES..=limit).contains(&total) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("a 9p message of {total} bytes (at most {limit})"),
        ));
    }
    let mut frame = vec![0; total];
    frame[..SIZE_BYTES].copy_from_slice(&size);
    source.read_exact(&mut frame[SIZE_BYTES..])?;
    Ok(Some(frame))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_carries_its_size_type_and_tag_in_front_of_the_fields() {
        let mut writer = Writer::new();
        writer.u32(7).text("ab");
        let frame = writer.finish(9, 0x0102);
        assert_eq!(frame, [15, 0, 0, 0, 9, 2, 1, 7, 0, 0, 0, 2, 0, b'a', b'b']);
    }

    #[test]
    fn a_reader_refuses_fields_beyond_the_message() {
        let frame = [10, 0, 0, 0, 100, 0, 0, 0, 1, 7];
        let mut reader = Reader::new(&frame);
        assert_eq!(reader.u16(), Ok(256));
        assert_eq!(reader.u32(), Err(EPROTO));
    }

    #[test]
    fn a_name_that_is_not_utf8_is_refused_with_eilseq() {
        let frame = [11, 0, 0, 0, 110, 0, 0, 2, 0, 0xff, 0xfe];
        assert_eq!(Reader::new(&frame).name(), Err(EILSEQ));
    }

    #[test]
    fn frames_are_read_whole_and_a_size_beyond_the_limit_is_refused() {
        let mut source: &[u8] = &[8, 0, 0, 0, 108, 1, 0, 9, 9, 9];
        assert_eq!(read_frame(&mut source, MAX_MESSAGE_SIZE).unwrap().unwrap(), [8, 0, 0, 0, 108, 1, 0, 9]);
        let mut huge: &[u8] = &[0, 0, 4, 0];
        assert!(read_frame(&mut huge, MAX_MESSAGE_SIZE).is_err());
        let mut empty: &[u8] = &[];
        assert!(read_frame(&mut empty, MAX_MESSAGE_SIZE).unwrap().is_none());
    }

    #[test]
    fn an_error_reply_names_the_errno() {
        assert_eq!(error_reply(5, ENOENT), [11, 0, 0, 0, RLERROR, 5, 0, 2, 0, 0, 0]);
    }
}
