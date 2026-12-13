use std::collections::BTreeSet;
use std::path::Path;

use crate::tree_listing::{Entry, Tree, read_tree};
use crate::workspace::Workspace;
use crate::{XtaskError, erofs_tools, files, layer_listing};

const LISTING_DIRECTORY: &str = "image-compare";
const LAYER_MARKERS: &[&str] = &["./usr/lib/kw-layers"];
const RANDOM_IDENTIFIERS_OF_THE_WARM_UP: &[&str] = &[
    "./home/user/.cache/Microsoft",
    "./home/user/.config/Thunar/uca.xml",
    "./home/user/.config/VSCodium/Local State",
    "./home/user/.config/VSCodium/User/History",
    "./home/user/.config/VSCodium/User/globalStorage",
];
const CACHES_OF_THE_WARM_UP: &[&str] = &[
    "./home/user/.cache/mesa_shader_cache_db",
    "./home/user/.config/VSCodium/Cache",
    "./home/user/.config/VSCodium/CachedData",
    "./home/user/.config/VSCodium/CachedProfilesData",
    "./home/user/.config/VSCodium/Code Cache",
    "./home/user/.config/VSCodium/DawnGraphiteCache",
    "./home/user/.config/VSCodium/DawnWebGPUCache",
    "./home/user/.config/VSCodium/GPUCache",
    "./home/user/.config/VSCodium/Shared Dictionary",
];
const TIME_NAMED_BY_THE_PANEL: &[&str] = &[
    "./home/user/.config/xfce4/panel",
    "./home/user/.config/xfce4/xfconf/xfce-perchannel-xml/xfce4-panel.xml",
];
const INSTALL_TIMES_IN_CACHES: &[&str] =
    &["./home/user/.cache/fontconfig", "./var/cache/fontconfig", "./var/cache/ldconfig/aux-cache"];
const EXPECTED_TO_DIFFER: [&[&str]; 4] = [
    RANDOM_IDENTIFIERS_OF_THE_WARM_UP,
    CACHES_OF_THE_WARM_UP,
    TIME_NAMED_BY_THE_PANEL,
    INSTALL_TIMES_IN_CACHES,
];

fn field_differences(left: &Entry, right: &Entry) -> Vec<String> {
    let links = if left.is_directory() || right.is_directory() {
        (&String::new(), &String::new())
    } else {
        (&left.links, &right.links)
    };
    let fields = [
        ("type", &left.kind, &right.kind),
        ("mode", &left.mode, &right.mode),
        ("owner", &left.owner, &right.owner),
        ("size", &left.size, &right.size),
        ("link target", &left.target, &right.target),
        ("content hash", &left.hash, &right.hash),
        ("link count", links.0, links.1),
    ];
    fields
        .iter()
        .filter(|(_, first, second)| first != second)
        .map(|(name, first, second)| format!("{name} {first:?} against {second:?}"))
        .collect()
}

fn is_excluded(path: &str, excluded: &[&str]) -> bool {
    excluded.iter().any(|prefix| Path::new(path).starts_with(prefix))
}

fn differences(left: &Tree, right: &Tree, excluded: &[&str]) -> Vec<String> {
    let paths: BTreeSet<&String> = left.keys().chain(right.keys()).collect();
    let mut found = Vec::new();
    for path in paths.into_iter().filter(|path| !is_excluded(path, excluded)) {
        match (left.get(path), right.get(path)) {
            (Some(first), Some(second)) => {
                found.extend(
                    field_differences(first, second).into_iter().map(|what| format!("{path}: {what}")),
                );
            }
            (Some(_), None) => found.push(format!("{path}: only in the first image")),
            (None, Some(_)) => found.push(format!("{path}: only in the second image")),
            (None, None) => {}
        }
    }
    found
}

fn expected_to_differ(strict: bool) -> Vec<&'static str> {
    if strict {
        return Vec::new();
    }
    EXPECTED_TO_DIFFER.iter().flat_map(|group| group.iter().copied()).collect()
}

fn always_excluded() -> Vec<&'static str> {
    LAYER_MARKERS.to_vec()
}

pub fn compare(
    workspace: &Workspace,
    first: &Path,
    second: &Path,
    strict: bool,
) -> Result<Vec<String>, XtaskError> {
    let directory = workspace.target.join(LISTING_DIRECTORY);
    files::recreate_directory(&directory)?;
    layer_listing::write_listings(
        workspace,
        &erofs_tools::for_workspace(workspace)?,
        &directory,
        &[first, second],
    )?;
    let (left, right) = (read_tree(&directory, 0)?, read_tree(&directory, 1)?);
    let mut excluded = expected_to_differ(strict);
    excluded.extend(always_excluded());
    Ok(differences(&left, &right, &excluded))
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::tree_listing::parse_tree;

    const ENTRY_FIELDS: usize = 9;
    const HASH_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const HASH_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    fn entries(records: &[[&str; ENTRY_FIELDS]]) -> Vec<u8> {
        records
            .iter()
            .flat_map(|record| record.iter().flat_map(|field| format!("{field}\0").into_bytes()))
            .collect()
    }

    fn hashes(records: &[(&str, &str)]) -> Vec<u8> {
        records.iter().flat_map(|(hash, path)| format!("{hash}  {path}\0").into_bytes()).collect()
    }

    fn tree(file_hash: &str, mode: &str) -> Tree {
        let listing = entries(&[
            ["d", "755", "0", "0", "4096", "", "1", "2", "."],
            ["f", mode, "0", "0", "3", "", "2", "1", "./etc/motd"],
            ["l", "777", "0", "0", "8", "motd.real", "3", "1", "./etc/issue"],
        ]);
        parse_tree(&listing, &hashes(&[(file_hash, "./etc/motd")])).unwrap()
    }

    #[test]
    fn reads_types_modes_owners_sizes_targets_and_hashes() {
        let tree = tree(HASH_A, "644");
        assert_eq!(tree.len(), 3);
        let file = &tree["./etc/motd"];
        assert_eq!((file.kind.as_str(), file.mode.as_str(), file.owner.as_str()), ("f", "644", "0:0"));
        assert_eq!((file.size.as_str(), file.hash.as_str()), ("3", HASH_A));
        assert_eq!(tree["./etc/issue"].target, "motd.real");
        assert_eq!(tree["."].size, "");
    }

    #[test]
    fn equal_trees_have_no_differences() {
        assert_eq!(differences(&tree(HASH_A, "644"), &tree(HASH_A, "644"), &[]), Vec::<String>::new());
    }

    #[test]
    fn names_each_path_and_field_that_differs() {
        let found = differences(&tree(HASH_A, "644"), &tree(HASH_B, "600"), &[]);
        assert_eq!(
            found,
            vec![
                "./etc/motd: mode \"644\" against \"600\"".to_owned(),
                format!("./etc/motd: content hash \"{HASH_A}\" against \"{HASH_B}\""),
            ]
        );
    }

    #[test]
    fn names_a_path_present_in_one_image_only() {
        let mut second = tree(HASH_A, "644");
        second.remove("./etc/issue");
        second.insert("./etc/extra".to_owned(), second["./etc/motd"].clone());
        let found = differences(&tree(HASH_A, "644"), &second, &[]);
        assert_eq!(
            found,
            vec![
                "./etc/extra: only in the second image".to_owned(),
                "./etc/issue: only in the first image".to_owned()
            ]
        );
    }

    #[test]
    fn a_changed_type_or_link_target_is_a_difference_and_a_directory_size_is_not() {
        let mut second = tree(HASH_A, "644");
        second.get_mut("./etc/issue").unwrap().target = "other".to_owned();
        second.get_mut("./etc/motd").unwrap().kind = "l".to_owned();
        let found = differences(&tree(HASH_A, "644"), &second, &[]);
        assert_eq!(found.len(), 2, "{found:?}");
        let mut resized = tree(HASH_A, "644");
        resized.get_mut(".").unwrap().size = String::new();
        assert_eq!(differences(&tree(HASH_A, "644"), &resized, &[]), Vec::<String>::new());
    }

    #[test]
    fn a_changed_link_count_is_a_difference_for_a_file_and_not_for_a_directory() {
        let mut second = tree(HASH_A, "644");
        second.get_mut("./etc/motd").unwrap().links = "2".to_owned();
        second.get_mut(".").unwrap().links = "9".to_owned();
        assert_eq!(
            differences(&tree(HASH_A, "644"), &second, &[]),
            vec!["./etc/motd: link count \"1\" against \"2\"".to_owned()]
        );
    }

    #[test]
    fn the_layer_markers_never_count_as_a_difference() {
        let mut second = tree(HASH_A, "644");
        second.insert("./usr/lib/kw-layers/ours".to_owned(), second["./etc/motd"].clone());
        assert_eq!(differences(&tree(HASH_A, "644"), &second, &always_excluded()), Vec::<String>::new());
    }

    #[test]
    fn skips_the_named_paths_and_everything_below_them() {
        let mut second = tree(HASH_B, "600");
        second.insert("./etc/motd.d/extra".to_owned(), second["./etc/motd"].clone());
        let found = differences(&tree(HASH_A, "644"), &second, &["./etc/motd", "./etc/motd.d"]);
        assert_eq!(found, Vec::<String>::new());
        let kept = differences(&tree(HASH_A, "644"), &second, &["./etc/motd"]);
        assert_eq!(kept, vec!["./etc/motd.d/extra: only in the second image".to_owned()]);
    }

    #[test]
    fn refuses_a_listing_that_stops_inside_a_record() {
        let mut cut = entries(&[["f", "644", "0", "0", "3", "", "5", "1", "./a"]]);
        cut.truncate(cut.len() - 3);
        assert!(matches!(parse_tree(&cut, &[]), Err(XtaskError::TreeListing(_))));
        assert!(matches!(parse_tree(&[], b"too short\0"), Err(XtaskError::TreeListing(_))));
    }

    #[test]
    fn keeps_file_names_with_spaces_and_tabs() {
        let listing = entries(&[["f", "644", "1000", "1000", "0", "", "4", "1", "./home/user/a b\tc"]]);
        let tree = parse_tree(&listing, &hashes(&[(HASH_A, "./home/user/a b\tc")])).unwrap();
        assert_eq!(tree["./home/user/a b\tc"].hash, HASH_A);
    }
}
