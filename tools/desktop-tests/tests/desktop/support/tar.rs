use std::collections::BTreeMap;

const BLOCK_BYTES: usize = 512;
const END_BLOCKS: usize = 2;
const CHECKSUM_DIGITS: usize = 6;
const CHECKSUM_AT: usize = 148;
const CHECKSUM_BYTES: usize = 8;
const BLANK: u8 = 0x20;
const NAME: (usize, usize) = (0, 100);
const MODE: (usize, usize) = (100, 8);
const UID: (usize, usize) = (108, 8);
const GID: (usize, usize) = (116, 8);
const SIZE: (usize, usize) = (124, 12);
const MTIME: (usize, usize) = (136, 12);
const TYPE_AT: usize = 156;
const LINK: (usize, usize) = (157, 100);
const MAGIC: (usize, usize) = (257, 8);
const MAJOR: (usize, usize) = (329, 8);
const MINOR: (usize, usize) = (337, 8);
const MAGIC_TEXT: &[u8] = b"ustar\x0000";
const PAX_NAME: &str = "PaxHeader";
const XATTR_PREFIX: &str = "SCHILY.xattr.";
const FIXED_MTIME: u64 = 1_767_225_600;
const DEFAULT_FILE_MODE: u32 = 0o644;
const DEFAULT_DIRECTORY_MODE: u32 = 0o755;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryType {
    File,
    HardLink,
    Symlink,
    CharDevice,
    Directory,
    Pax,
}

impl EntryType {
    const fn code(self) -> u8 {
        match self {
            Self::File => b'0',
            Self::HardLink => b'1',
            Self::Symlink => b'2',
            Self::CharDevice => b'3',
            Self::Directory => b'5',
            Self::Pax => b'x',
        }
    }
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub path: String,
    pub kind: EntryType,
    pub content: Vec<u8>,
    pub mode: Option<u32>,
    pub uid: u32,
    pub gid: u32,
    pub link: String,
    pub major: u32,
    pub minor: u32,
    pub xattrs: BTreeMap<String, String>,
}

impl Entry {
    fn new(path: &str, kind: EntryType) -> Self {
        Self {
            path: path.to_owned(),
            kind,
            content: Vec::new(),
            mode: None,
            uid: 0,
            gid: 0,
            link: String::new(),
            major: 0,
            minor: 0,
            xattrs: BTreeMap::new(),
        }
    }

    pub fn directory(path: &str) -> Self {
        Self::new(path, EntryType::Directory)
    }

    pub fn file(path: &str, content: &str) -> Self {
        Self { content: content.as_bytes().to_vec(), ..Self::new(path, EntryType::File) }
    }

    pub fn empty_file(path: &str) -> Self {
        Self::new(path, EntryType::File)
    }

    pub fn hard_link(path: &str, target: &str) -> Self {
        Self { link: target.to_owned(), ..Self::new(path, EntryType::HardLink) }
    }

    pub fn symlink(path: &str, target: &str) -> Self {
        Self { link: target.to_owned(), ..Self::new(path, EntryType::Symlink) }
    }

    pub fn whiteout(path: &str) -> Self {
        Self::new(path, EntryType::CharDevice)
    }

    pub fn with_mode(self, mode: u32) -> Self {
        Self { mode: Some(mode), ..self }
    }

    pub fn owned_by(self, uid: u32, gid: u32) -> Self {
        Self { uid, gid, ..self }
    }

    pub fn with_xattr(mut self, name: &str, value: &str) -> Self {
        self.xattrs.insert(name.to_owned(), value.to_owned());
        self
    }
}

fn put(header: &mut [u8], (at, length): (usize, usize), text: &[u8]) {
    let taken = text.len().min(length);
    header[at..at + taken].copy_from_slice(&text[..taken]);
}

fn octal(value: u64, digits: usize) -> String {
    format!("{value:0digits$o}")
}

fn number_field(header: &mut [u8], field: (usize, usize), value: u64) {
    put(header, field, format!("{}\0", octal(value, field.1 - 1)).as_bytes());
}

fn seal_checksum(header: &mut [u8]) {
    header[CHECKSUM_AT..CHECKSUM_AT + CHECKSUM_BYTES].fill(BLANK);
    let sum: u64 = header.iter().map(|byte| u64::from(*byte)).sum();
    put(header, (CHECKSUM_AT, CHECKSUM_BYTES), format!("{}\0 ", octal(sum, CHECKSUM_DIGITS)).as_bytes());
}

fn header_of(entry: &Entry, size: usize, mode: u32) -> Vec<u8> {
    let mut header = vec![0; BLOCK_BYTES];
    put(&mut header, NAME, entry.path.as_bytes());
    number_field(&mut header, MODE, u64::from(mode));
    number_field(&mut header, UID, u64::from(entry.uid));
    number_field(&mut header, GID, u64::from(entry.gid));
    number_field(&mut header, SIZE, size as u64);
    number_field(&mut header, MTIME, FIXED_MTIME);
    header[TYPE_AT] = entry.kind.code();
    put(&mut header, LINK, entry.link.as_bytes());
    put(&mut header, MAGIC, MAGIC_TEXT);
    number_field(&mut header, MAJOR, u64::from(entry.major));
    number_field(&mut header, MINOR, u64::from(entry.minor));
    seal_checksum(&mut header);
    header
}

fn padded(mut content: Vec<u8>) -> Vec<u8> {
    let rest = content.len() % BLOCK_BYTES;
    if rest != 0 {
        content.resize(content.len() + BLOCK_BYTES - rest, 0);
    }
    content
}

fn record(key: &str, value: &str) -> String {
    let body = format!(" {key}={value}\n");
    let mut length = body.len() + 1;
    while length.to_string().len() + body.len() != length {
        length = length.to_string().len() + body.len();
    }
    format!("{length}{body}")
}

fn extended_header(entry: &Entry) -> Vec<u8> {
    if entry.xattrs.is_empty() {
        return Vec::new();
    }
    let records: String =
        entry.xattrs.iter().map(|(name, value)| record(&format!("{XATTR_PREFIX}{name}"), value)).collect();
    let pax = Entry { content: records.clone().into_bytes(), ..Entry::new(PAX_NAME, EntryType::Pax) };
    let mut block = header_of(&pax, records.len(), DEFAULT_FILE_MODE);
    block.extend(padded(records.into_bytes()));
    block
}

fn entry_blocks(entry: &Entry) -> Vec<u8> {
    let mode = entry.mode.unwrap_or(if entry.kind == EntryType::Directory {
        DEFAULT_DIRECTORY_MODE
    } else {
        DEFAULT_FILE_MODE
    });
    let content = if entry.kind == EntryType::File { entry.content.clone() } else { Vec::new() };
    let mut blocks = extended_header(entry);
    blocks.extend(header_of(entry, content.len(), mode));
    blocks.extend(padded(content));
    blocks
}

pub fn tar_of(entries: &[Entry]) -> Vec<u8> {
    let mut archive: Vec<u8> = entries.iter().flat_map(entry_blocks).collect();
    archive.resize(archive.len() + BLOCK_BYTES * END_BLOCKS, 0);
    archive
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_archive_is_whole_blocks_ending_in_two_empty_blocks() {
        let tar = tar_of(&[Entry::directory("a"), Entry::file("a/b", "hello")]);
        assert_eq!(tar.len() % BLOCK_BYTES, 0);
        assert!(tar[tar.len() - BLOCK_BYTES * END_BLOCKS..].iter().all(|byte| *byte == 0));
        assert_eq!(&tar[BLOCK_BYTES * 2..BLOCK_BYTES * 2 + 5], b"hello");
    }

    #[test]
    fn a_header_checksum_sums_the_header_with_the_field_read_as_blanks() {
        let tar = tar_of(&[Entry::file("x", "y")]);
        let header = &tar[..BLOCK_BYTES];
        let stored = u64::from_str_radix(
            std::str::from_utf8(&header[CHECKSUM_AT..CHECKSUM_AT + CHECKSUM_DIGITS]).unwrap(),
            8,
        )
        .unwrap();
        let mut blanked = header.to_vec();
        blanked[CHECKSUM_AT..CHECKSUM_AT + CHECKSUM_BYTES].fill(BLANK);
        assert_eq!(stored, blanked.iter().map(|byte| u64::from(*byte)).sum::<u64>());
    }

    #[test]
    fn extended_attributes_travel_in_a_pax_record_before_their_entry() {
        let tar = tar_of(&[Entry::file("x", "y").with_xattr("user.kw", "abc")]);
        assert_eq!(tar[TYPE_AT], b'x');
        let text = String::from_utf8_lossy(&tar[BLOCK_BYTES..BLOCK_BYTES * 2]).into_owned();
        assert!(text.contains("SCHILY.xattr.user.kw=abc"), "{text}");
        assert_eq!(tar[BLOCK_BYTES * 2 + TYPE_AT], b'0');
    }

    #[test]
    fn a_pax_record_states_its_own_length() {
        let text = record("key", "value");
        let (length, rest) = text.split_once(' ').unwrap();
        assert_eq!(length.parse::<usize>().unwrap(), text.len());
        assert_eq!(rest, "key=value\n");
    }
}
