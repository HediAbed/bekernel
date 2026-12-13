use crate::descriptors::OpenFile;

const BYTE_ORDER_MARK: char = '\u{feff}';
const CURRENT_DIRECTORY_PREFIX: &str = "./";
const ROOT_PREFIX: &str = "/";

#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    name: String,
    length: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Catalog {
    entries: Vec<Entry>,
}

fn without_leading_roots(mut path: &str) -> &str {
    while let Some(rest) =
        path.strip_prefix(CURRENT_DIRECTORY_PREFIX).or_else(|| path.strip_prefix(ROOT_PREFIX))
    {
        path = rest;
    }
    path
}

impl Catalog {
    pub fn push(&mut self, name: &[u8], length: u64) {
        self.entries.push(Entry { name: String::from_utf8_lossy(name).into_owned(), length });
    }

    #[must_use]
    pub fn lookup(&self, path: &[u8]) -> Option<OpenFile> {
        let decoded = String::from_utf8_lossy(path);
        let text = decoded.strip_prefix(BYTE_ORDER_MARK).unwrap_or(&decoded);
        let name = without_leading_roots(text);
        let (position, entry) = self.entries.iter().enumerate().find(|(_, entry)| entry.name == name)?;
        Some(OpenFile { index: u32::try_from(position).ok()?, length: entry.length, position: 0 })
    }
}
