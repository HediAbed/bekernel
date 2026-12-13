use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use crate::support::environment::{Environment, erofs_tools, xtask_binary};
use crate::support::failure::{Failure, Outcome, ensure, ensure_eq};
use crate::support::layers::{pack_test_layer, read_manifest, write_manifest};
use crate::support::machine::{boot_without_display, create_data_disk, shell};
use crate::support::process::{TOOL_DEADLINE, run_tool};
use crate::support::suite::{Stops, run_suite};
use crate::support::tar::Entry;
use build_record::LayerEntry;

const BOOT_CPUS: u32 = 2;
const XATTR_READER: &str = r#"$b = "\0" x 64; $n = syscall(8, $ARGV[0], $ARGV[1], $b, 64); print $n < 0 ? "error $!" : substr($b, 0, $n);"#;
const TEST_ROOT: &str = "kw-test";
const ENTRY_FIELDS: usize = 9;
const FIND_FORMAT: &str = "%y %m %U %G %s %l %n %p\\n";
const DISTRO_STATE: &str = "/data/distros/debian";
const LIST_COMMAND: &str = "list-trees";
const SETUID_MODE: u32 = 0o4755;
const MODES_UID: u32 = 1000;
const MODES_GID: u32 = 1001;
const HEX_ID_LENGTH: usize = 12;

fn lower_entries() -> Vec<Entry> {
    vec![
        Entry::directory(TEST_ROOT),
        Entry::file(&format!("{TEST_ROOT}/keep"), "kept"),
        Entry::file(&format!("{TEST_ROOT}/deleted"), "old"),
        Entry::directory(&format!("{TEST_ROOT}/replaced")),
        Entry::file(&format!("{TEST_ROOT}/replaced/old"), "old"),
        Entry::file(&format!("{TEST_ROOT}/modes"), "modes")
            .with_mode(SETUID_MODE)
            .owned_by(MODES_UID, MODES_GID)
            .with_xattr("user.kw", "abc"),
        Entry::file(&format!("{TEST_ROOT}/link-a"), "linked"),
        Entry::hard_link(&format!("{TEST_ROOT}/link-b"), &format!("{TEST_ROOT}/link-a")),
        Entry::symlink(&format!("{TEST_ROOT}/symlink"), "keep"),
    ]
}

fn upper_entries(extra: Vec<Entry>) -> Vec<Entry> {
    let mut entries = vec![
        Entry::directory(TEST_ROOT),
        Entry::whiteout(&format!("{TEST_ROOT}/deleted")),
        Entry::directory(&format!("{TEST_ROOT}/replaced")).with_xattr("trusted.overlay.opaque", "y"),
        Entry::file(&format!("{TEST_ROOT}/replaced/new"), "new"),
    ];
    entries.extend(extra);
    entries
}

fn layer_set_with(
    root: &Path,
    name: &str,
    layers_directory: &Path,
    layers: [&LayerEntry; 3],
) -> Outcome<PathBuf> {
    let set = root.join(name);
    fs::create_dir_all(&set)?;
    let [base, lower, upper] = layers;
    symlink(layers_directory.join(&base.file), set.join(&base.file))?;
    for layer in [lower, upper] {
        symlink(root.join("built").join(&layer.file), set.join(&layer.file))?;
    }
    write_manifest(&set, vec![base.clone(), lower.clone(), upper.clone()])?;
    Ok(set)
}

fn describe_entry(fields: [&str; 8]) -> String {
    let [kind, mode, owner, group, size, target, links, path] = fields;
    let is_directory = kind == "d";
    let is_symlink = kind == "l";
    [
        kind,
        if is_symlink { "" } else { mode },
        owner,
        group,
        if is_directory { "" } else { size },
        target,
        if is_directory { "" } else { links },
        path,
    ]
    .join(" ")
}

fn normalized(record: &[&str]) -> String {
    let path = record[ENTRY_FIELDS - 1].strip_prefix('.').unwrap_or(record[ENTRY_FIELDS - 1]);
    describe_entry([record[0], record[1], record[2], record[3], record[4], record[5], record[7], path])
}

fn merged_listing_of(layers: &Path, output: &Path) -> Outcome<Vec<String>> {
    let tools = erofs_tools()?;
    run_tool(&xtask_binary()?, &[Path::new(LIST_COMMAND), &tools, output, layers], TOOL_DEADLINE)?;
    let text = fs::read_to_string(output.join("0.entries"))?;
    let mut fields: Vec<&str> = text.split('\0').collect();
    fields.pop();
    let prefix = format!("./{TEST_ROOT}");
    let mut listing: Vec<String> = fields
        .as_chunks::<ENTRY_FIELDS>()
        .0
        .iter()
        .filter(|record| record[ENTRY_FIELDS - 1].starts_with(&prefix))
        .map(|record| normalized(record))
        .collect();
    listing.sort();
    Ok(listing)
}

fn guest_normalized(line: &str) -> String {
    let parts: Vec<&str> = line.split(' ').collect();
    let (head, rest) = parts.split_at(5);
    let (target, tail) = rest.split_at(rest.len() - 2);
    describe_entry([head[0], head[1], head[2], head[3], head[4], &target.join(" "), tail[0], tail[1]])
}

fn is_layer_change(history: &str) -> bool {
    const MARKER: &str = "layers changed: test-upper: ";
    history.match_indices(MARKER).any(|(at, _)| {
        let rest = &history[at + MARKER.len()..];
        let (before, after) = rest.split_once(" -> ").unwrap_or_default();
        let is_id = |id: &str| {
            id.len() == HEX_ID_LENGTH
                && id.bytes().all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        };
        is_id(before) && is_id(after)
    })
}

struct Sets {
    root: tempfile::TempDir,
    first: PathBuf,
    second: PathBuf,
    stops: Stops,
}

fn prepare(stops: Stops) -> Result<Sets, Failure> {
    let tools = erofs_tools()?;
    let environment = Environment::read()?;
    let root = tempfile::tempdir()?;
    let built = root.path().join("built");
    let base = read_manifest(&environment.layers)?
        .layers
        .into_iter()
        .next()
        .ok_or_else(|| Failure("the pinned layers are empty".to_owned()))?;
    let lower = pack_test_layer(&tools, &built, "test-lower", lower_entries())?;
    let upper = pack_test_layer(&tools, &built, "test-upper", upper_entries(Vec::new()))?;
    let changed = pack_test_layer(
        &tools,
        &built,
        "test-upper",
        upper_entries(vec![Entry::file(&format!("{TEST_ROOT}/more"), "more")]),
    )?;
    let first = layer_set_with(root.path(), "first", &environment.layers, [&base, &lower, &upper])?;
    let second = layer_set_with(root.path(), "second", &environment.layers, [&base, &lower, &changed])?;
    Ok(Sets { root, first, second, stops })
}

fn shows_what_upper_layers_add_and_hide(sets: &Sets) -> Outcome {
    let guest = boot_without_display(&sets.stops, &sets.first, None, BOOT_CPUS)?;
    ensure_eq(&shell(&guest, &format!("cat /{TEST_ROOT}/keep"))?, &"kept".to_owned(), || {
        "the kept file".to_owned()
    })?;
    ensure_eq(
        &shell(&guest, &format!("test ! -e /{TEST_ROOT}/deleted && echo gone"))?,
        &"gone".to_owned(),
        || "the deleted file".to_owned(),
    )?;
    ensure_eq(&shell(&guest, &format!("ls /{TEST_ROOT}/replaced"))?, &"new".to_owned(), || {
        "the replaced directory".to_owned()
    })?;
    ensure_eq(&shell(&guest, &format!("readlink /{TEST_ROOT}/symlink"))?, &"keep".to_owned(), || {
        "the symlink".to_owned()
    })
}

fn keeps_links_modes_owners_and_attributes(sets: &Sets) -> Outcome {
    let guest = boot_without_display(&sets.stops, &sets.first, None, BOOT_CPUS)?;
    ensure_eq(
        &shell(&guest, &format!("stat -c '%a %u %g' /{TEST_ROOT}/modes"))?,
        &format!("4755 {MODES_UID} {MODES_GID}"),
        || "the mode and owner".to_owned(),
    )?;
    ensure_eq(
        &shell(&guest, &format!("perl -e '{XATTR_READER}' /{TEST_ROOT}/modes user.kw"))?,
        &"abc".to_owned(),
        || "the extended attribute".to_owned(),
    )?;
    let links = shell(&guest, &format!("stat -c '%i %h' /{TEST_ROOT}/link-a /{TEST_ROOT}/link-b"))?;
    let rows: Vec<Vec<&str>> = links.lines().map(|line| line.split(' ').collect()).collect();
    ensure_eq(&rows.len(), &2, || format!("the hard link rows: {links}"))?;
    ensure_eq(&rows[0][0], &rows[1][0], || "the hard links do not share an inode".to_owned())?;
    ensure_eq(&rows[0][1], &"2", || "the hard link count".to_owned())
}

fn lists_the_merged_tree_the_way_the_machine_sees_it(sets: &Sets) -> Outcome {
    let listed = merged_listing_of(&sets.first, &sets.root.path().join("listing"))?;
    let guest = boot_without_display(&sets.stops, &sets.first, None, BOOT_CPUS)?;
    let seen = shell(&guest, &format!("find /{TEST_ROOT} -printf '{FIND_FORMAT}'"))?;
    let mut seen: Vec<String> = seen.lines().map(guest_normalized).collect();
    seen.sort();
    ensure_eq(&listed, &seen, || "the merged listing against the booted machine".to_owned())?;
    ensure(listed.len() > 1, || "the merged listing holds one entry or none".to_owned())
}

fn keeps_saved_changes_when_the_top_layer_changes(sets: &Sets) -> Outcome {
    let disk = sets.root.path().join("data.img");
    create_data_disk(&disk)?;
    let before = boot_without_display(&sets.stops, &sets.first, Some(&disk), BOOT_CPUS)?;
    shell(&before, "echo saved > /root/kept && sync")?;
    ensure_eq(
        &shell(&before, &format!("test -s {DISTRO_STATE}/lower && echo recorded"))?,
        &"recorded".to_owned(),
        || "the recorded lower layers".to_owned(),
    )?;
    before.stop();
    let after = boot_without_display(&sets.stops, &sets.second, Some(&disk), BOOT_CPUS)?;
    ensure_eq(&shell(&after, "cat /root/kept")?, &"saved".to_owned(), || "the saved change".to_owned())?;
    ensure_eq(&shell(&after, &format!("cat /{TEST_ROOT}/more"))?, &"more".to_owned(), || {
        "the changed layer".to_owned()
    })?;
    let history = shell(&after, &format!("cat {DISTRO_STATE}/history"))?;
    ensure(is_layer_change(&history), || {
        format!("the history does not end with the layer change: {history}")
    })?;
    ensure(!history.contains("base") && !history.contains("test-lower"), || {
        format!("the history names a layer that did not change: {history}")
    })
}

#[test]
#[ignore = "boots the desktop image, cargo xtask desktop-tests runs it"]
fn run() -> Result<(), String> {
    run_suite("layers", |steps| {
        let sets = prepare(steps.stops())?;
        steps.step("shows what the upper layers add and hides what they delete or replace", || {
            shows_what_upper_layers_add_and_hide(&sets)
        });
        steps.step("keeps hard links, modes, owners and extended attributes", || {
            keeps_links_modes_owners_and_attributes(&sets)
        });
        steps.step("lists the merged tree the way the booted machine sees it", || {
            lists_the_merged_tree_the_way_the_machine_sees_it(&sets)
        });
        steps.step(
            "keeps the saved changes when the top layer changes and names that layer in the history",
            || keeps_saved_changes_when_the_top_layer_changes(&sets),
        );
        Ok(())
    })
}
