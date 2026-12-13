use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use crate::XtaskError;

const ENTRIES_EXTENSION: &str = "entries";
const HASHES_EXTENSION: &str = "hashes";
const FIELD_END: char = '\0';
const ENTRY_FIELDS: usize = 9;
const HASH_DIGITS: usize = 64;
const HASH_GAP: &str = "  ";
const DIRECTORY_KIND: &str = "d";
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub kind: String,
    pub mode: String,
    pub owner: String,
    pub size: String,
    pub target: String,
    pub hash: String,
    pub inode: String,
    pub links: String,
}

impl Entry {
    pub fn is_directory(&self) -> bool {
        self.kind == DIRECTORY_KIND
    }
}

pub type Tree = BTreeMap<String, Entry>;

fn bad_listing(reason: &str) -> XtaskError {
    XtaskError::TreeListing(reason.to_owned())
}

fn hashes_of(listing: &str) -> Result<BTreeMap<String, String>, XtaskError> {
    let mut hashes = BTreeMap::new();
    for record in listing.split(FIELD_END).filter(|record| !record.is_empty()) {
        let (hash, rest) =
            record.split_at_checked(HASH_DIGITS).ok_or_else(|| bad_listing("a hash record is too short"))?;
        let path = rest.strip_prefix(HASH_GAP).ok_or_else(|| bad_listing("a hash record has no path"))?;
        hashes.insert(path.to_owned(), hash.to_owned());
    }
    Ok(hashes)
}

fn entry_of(record: &[&str; ENTRY_FIELDS], hash: String) -> Entry {
    let [kind, mode, user, group, size, target, inode, links, _path] = record;
    let size = if *kind == DIRECTORY_KIND { String::new() } else { (*size).to_owned() };
    Entry {
        kind: (*kind).to_owned(),
        mode: (*mode).to_owned(),
        owner: format!("{user}:{group}"),
        size,
        target: (*target).to_owned(),
        hash,
        inode: (*inode).to_owned(),
        links: (*links).to_owned(),
    }
}

pub fn parse_tree(entries: &[u8], hashes: &[u8]) -> Result<Tree, XtaskError> {
    let entries = String::from_utf8_lossy(entries);
    let mut hashes = hashes_of(&String::from_utf8_lossy(hashes))?;
    let fields: Vec<&str> = entries.split(FIELD_END).collect();
    let (records, rest) = fields.as_chunks::<{ ENTRY_FIELDS }>();
    if !matches!(rest, [last] if last.is_empty()) {
        return Err(bad_listing("the entry listing ends inside a record"));
    }
    let mut tree = Tree::new();
    for record in records {
        let path = record[ENTRY_FIELDS - 1].to_owned();
        let hash = hashes.remove(&path).unwrap_or_default();
        tree.insert(path, entry_of(record, hash));
    }
    Ok(tree)
}

fn read(directory: &Path, index: usize, extension: &str) -> Result<Vec<u8>, XtaskError> {
    let path = directory.join(format!("{index}.{extension}"));
    fs::read(&path).map_err(XtaskError::io(&path))
}

pub fn read_tree(directory: &Path, index: usize) -> Result<Tree, XtaskError> {
    parse_tree(&read(directory, index, ENTRIES_EXTENSION)?, &read(directory, index, HASHES_EXTENSION)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    fn record(kind: &str, path: &str) -> String {
        [kind, "644", "0", "0", "3", "", "7", "2", path].join("\0") + "\0"
    }

    #[test]
    fn reads_the_inode_and_the_link_count_of_each_entry() {
        let tree = parse_tree(record("f", "./a").as_bytes(), format!("{HASH}  ./a\0").as_bytes()).unwrap();
        assert_eq!((tree["./a"].inode.as_str(), tree["./a"].links.as_str()), ("7", "2"));
        assert_eq!(tree["./a"].hash, HASH);
    }
}
