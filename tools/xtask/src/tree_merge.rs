use std::collections::{HashMap, HashSet};

use crate::XtaskError;

pub const ENTRY_FIELDS: usize = 9;
const PATH_FIELD: usize = ENTRY_FIELDS - 1;
const KIND_FIELD: usize = 0;
const DIRECTORY_KIND: &str = "d";
const FILE_KIND: &str = "f";
const FIELD_END: char = '\0';
const PATH_SEPARATOR: char = '/';
const HASH_GAP: &str = "  ";

pub type Record = Vec<String>;

#[derive(Debug, Default)]
pub struct LayerListing {
    pub records: Vec<Record>,
    pub hashes: HashMap<String, String>,
    pub whiteouts: HashSet<String>,
    pub opaque: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct MergedListing {
    pub entries: String,
    pub hashes: String,
}

struct Placed<'a> {
    path: &'a str,
    record: &'a Record,
    layer: usize,
}

#[derive(Default)]
struct Merged<'a> {
    order: Vec<Option<Placed<'a>>>,
    positions: HashMap<&'a str, usize>,
}

impl<'a> Merged<'a> {
    fn kind_at(&self, path: &str) -> Option<&str> {
        let position = *self.positions.get(path)?;
        self.order[position].as_ref().map(|placed| placed.record[KIND_FIELD].as_str())
    }

    fn remove_below(&mut self, directory: &str) {
        let prefix = format!("{directory}{PATH_SEPARATOR}");
        let below: Vec<&'a str> =
            self.positions.keys().copied().filter(|path| path.starts_with(&prefix)).collect();
        for path in below {
            self.delete(path);
        }
    }

    fn delete(&mut self, path: &str) {
        if let Some(position) = self.positions.remove(path) {
            self.order[position] = None;
        }
    }

    fn remove(&mut self, path: &str) {
        if self.kind_at(path) == Some(DIRECTORY_KIND) {
            self.remove_below(path);
        }
        self.delete(path);
    }

    fn place(&mut self, record: &'a Record, layer: usize) {
        let path = record[PATH_FIELD].as_str();
        let replaces_directory =
            self.kind_at(path) == Some(DIRECTORY_KIND) && record[KIND_FIELD] != DIRECTORY_KIND;
        if replaces_directory {
            self.remove_below(path);
        }
        let placed = Placed { path, record, layer };
        if let Some(&position) = self.positions.get(path) {
            self.order[position] = Some(placed);
        } else {
            self.positions.insert(path, self.order.len());
            self.order.push(Some(placed));
        }
    }

    fn stack(&mut self, listing: &'a LayerListing, layer: usize) {
        for directory in &listing.opaque {
            self.remove_below(directory);
        }
        for record in &listing.records {
            let path = record[PATH_FIELD].as_str();
            if listing.whiteouts.contains(path) {
                self.remove(path);
            } else {
                self.place(record, layer);
            }
        }
    }
}

fn terminated(fields: &[String]) -> String {
    fields.iter().fold(String::new(), |mut text, field| {
        text.push_str(field);
        text.push(FIELD_END);
        text
    })
}

pub fn parse_records(text: &str) -> Result<Vec<Record>, XtaskError> {
    let mut fields: Vec<&str> = text.split(FIELD_END).collect();
    fields.pop();
    if !fields.len().is_multiple_of(ENTRY_FIELDS) {
        return Err(XtaskError::TreeListing("the entry listing ends inside a record".to_owned()));
    }
    Ok(fields.chunks(ENTRY_FIELDS).map(|chunk| chunk.iter().map(ToString::to_string).collect()).collect())
}

pub fn parse_hashes(text: &str) -> HashMap<String, String> {
    let mut hashes = HashMap::new();
    for line in text.split(FIELD_END).filter(|line| !line.is_empty()) {
        if let Some((hash, path)) = line.split_once(HASH_GAP) {
            hashes.insert(path.to_owned(), hash.to_owned());
        }
    }
    hashes
}

pub fn merge_layers(layers: &[LayerListing]) -> Result<MergedListing, XtaskError> {
    let mut merged = Merged::default();
    for (index, layer) in layers.iter().enumerate() {
        merged.stack(layer, index);
    }
    let mut entries = String::new();
    let mut hashes = String::new();
    for placed in merged.order.iter().flatten() {
        entries.push_str(&terminated(placed.record));
        if placed.record[KIND_FIELD] != FILE_KIND {
            continue;
        }
        let hash = layers[placed.layer].hashes.get(placed.path).ok_or_else(|| {
            XtaskError::TreeListing(format!("the file {} has no hash in its layer", placed.path))
        })?;
        hashes.push_str(hash);
        hashes.push_str(HASH_GAP);
        hashes.push_str(placed.path);
        hashes.push(FIELD_END);
    }
    Ok(MergedListing { entries, hashes })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Options {
        size: &'static str,
        inode: &'static str,
        links: &'static str,
    }

    const DEFAULT: Options = Options { size: "1", inode: "1", links: "1" };

    fn record(kind: &str, path: &str, options: &Options) -> Record {
        [kind, "644", "0", "0", options.size, "", options.inode, options.links, path]
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    fn plain(kind: &str, path: &str) -> Record {
        record(kind, path, &DEFAULT)
    }

    fn layer(
        records: Vec<Record>,
        hashes: &[(&str, &str)],
        whiteouts: &[&str],
        opaque: &[&str],
    ) -> LayerListing {
        LayerListing {
            records,
            hashes: hashes.iter().map(|(path, hash)| ((*path).to_owned(), (*hash).to_owned())).collect(),
            whiteouts: whiteouts.iter().map(ToString::to_string).collect(),
            opaque: opaque.iter().map(ToString::to_string).collect(),
        }
    }

    fn merged_paths(layers: &[LayerListing]) -> Vec<String> {
        let mut paths: Vec<String> = parse_records(&merge_layers(layers).unwrap().entries)
            .unwrap()
            .into_iter()
            .map(|fields| fields[PATH_FIELD].clone())
            .collect();
        paths.sort();
        paths
    }

    fn below() -> LayerListing {
        layer(
            vec![
                plain("d", "."),
                plain("d", "./etc"),
                record("f", "./etc/motd", &Options { size: "3", ..DEFAULT }),
                plain("f", "./etc/issue"),
            ],
            &[("./etc/motd", "aa"), ("./etc/issue", "bb")],
            &[],
            &[],
        )
    }

    #[test]
    fn an_upper_file_replaces_the_lower_one_and_brings_its_own_hash() {
        let above = layer(
            vec![record("f", "./etc/motd", &Options { size: "9", ..DEFAULT })],
            &[("./etc/motd", "cc")],
            &[],
            &[],
        );
        let merged = merge_layers(&[below(), above]).unwrap();
        let records = parse_records(&merged.entries).unwrap();
        let motd = records.iter().find(|fields| fields[PATH_FIELD] == "./etc/motd").unwrap();
        assert_eq!(motd[4], "9");
        let hashes = parse_hashes(&merged.hashes);
        assert_eq!(hashes["./etc/motd"], "cc");
        assert_eq!(hashes["./etc/issue"], "bb");
    }

    #[test]
    fn a_whiteout_hides_the_lower_file_and_a_lower_directory_with_everything_in_it() {
        let file = layer(vec![plain("c", "./etc/issue")], &[], &["./etc/issue"], &[]);
        assert_eq!(merged_paths(&[below(), file]), [".", "./etc", "./etc/motd"]);
        let directory = layer(vec![plain("c", "./etc")], &[], &["./etc"], &[]);
        assert_eq!(merged_paths(&[below(), directory]), ["."]);
    }

    #[test]
    fn an_opaque_directory_hides_what_the_lower_layers_hold_in_it_and_keeps_its_own_files() {
        let above = layer(
            vec![plain("d", "./etc"), plain("f", "./etc/new")],
            &[("./etc/new", "dd")],
            &[],
            &["./etc"],
        );
        assert_eq!(merged_paths(&[below(), above]), [".", "./etc", "./etc/new"]);
    }

    #[test]
    fn a_directory_that_is_not_opaque_keeps_the_lower_files_and_a_file_over_a_directory_removes_it() {
        let merged =
            layer(vec![plain("d", "./etc"), plain("f", "./etc/new")], &[("./etc/new", "dd")], &[], &[]);
        assert_eq!(
            merged_paths(&[below(), merged]),
            [".", "./etc", "./etc/issue", "./etc/motd", "./etc/new"]
        );
        let replaced = layer(vec![plain("f", "./etc")], &[("./etc", "ee")], &[], &[]);
        assert_eq!(merged_paths(&[below(), replaced]), [".", "./etc"]);
    }

    #[test]
    fn two_names_of_one_file_keep_their_inode_and_link_count_from_the_layer_that_holds_them() {
        let linked_options = Options { inode: "7", links: "2", ..DEFAULT };
        let linked = layer(
            vec![record("f", "./a", &linked_options), record("f", "./b", &linked_options)],
            &[("./a", "ff"), ("./b", "ff")],
            &[],
            &[],
        );
        let records = parse_records(&merge_layers(&[below(), linked]).unwrap().entries).unwrap();
        let linked_records: Vec<&Record> = records.iter().filter(|fields| fields[6] == "7").collect();
        assert_eq!(linked_records.len(), 2);
        assert!(linked_records.iter().all(|fields| fields[7] == "2"));
    }

    #[test]
    fn keeps_the_position_of_a_replaced_entry_and_appends_one_that_was_removed_and_placed_again() {
        let first =
            layer(vec![plain("f", "./a"), plain("f", "./b")], &[("./a", "1"), ("./b", "2")], &[], &[]);
        let second = layer(vec![plain("f", "./a")], &[("./a", "3")], &[], &[]);
        let paths = |layers: &[LayerListing]| -> Vec<String> {
            parse_records(&merge_layers(layers).unwrap().entries)
                .unwrap()
                .into_iter()
                .map(|fields| fields[PATH_FIELD].clone())
                .collect()
        };
        assert_eq!(paths(&[first, second]), ["./a", "./b"]);
        let gone = layer(vec![plain("c", "./a")], &[], &["./a"], &[]);
        let back = layer(vec![plain("f", "./a")], &[("./a", "4")], &[], &[]);
        let before =
            layer(vec![plain("f", "./a"), plain("f", "./b")], &[("./a", "1"), ("./b", "2")], &[], &[]);
        assert_eq!(paths(&[before, gone, back]), ["./b", "./a"]);
    }

    #[test]
    fn refuses_an_entry_listing_that_ends_inside_a_record() {
        assert!(parse_records("f\x00644\x00").is_err());
    }
}
