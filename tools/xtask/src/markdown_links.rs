use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::source::{FIRST_LINE, LINE_END};

const MARKDOWN_EXTENSION: &str = "md";
const FENCE_MARKERS: [&str; 2] = ["```", "~~~"];
const LINK_OPEN: &str = "](";
const EXTERNAL_MARKS: [&str; 3] = ["://", "mailto:", "tel:"];
const ANCHOR_MARK: char = '#';
const CODE_SPAN_MARK: char = '`';
const HEADING_MARK: char = '#';
const MAX_HEADING_LEVEL: usize = 6;
const PATH_SEPARATOR: char = '/';
const CURRENT_SEGMENT: &str = ".";
const PARENT_SEGMENT: &str = "..";
const SLUG_SEPARATOR: char = '-';
const SLUG_KEPT: [char; 2] = ['-', '_'];
const LINK_TEXT_OPEN: char = '[';
const DESTINATION_OPEN: char = '(';
const DESTINATION_CLOSE: char = ')';
const AUTOLINK_BRACKETS: [char; 2] = ['<', '>'];

#[derive(Debug, Default)]
struct Parsed {
    links: Vec<(usize, String)>,
    anchors: BTreeSet<String>,
}

pub fn is_markdown(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case(MARKDOWN_EXTENSION))
}

fn fence_marker(line: &str) -> Option<&'static str> {
    let line = line.trim_start();
    FENCE_MARKERS.into_iter().find(|marker| line.starts_with(marker))
}

fn without_code_spans(line: &str) -> String {
    let mut inside = false;
    line.chars()
        .filter(|character| {
            if *character == CODE_SPAN_MARK {
                inside = !inside;
                return false;
            }
            !inside
        })
        .collect()
}

fn destination_end(after: &str) -> usize {
    let mut depth = 1_usize;
    for (index, character) in after.char_indices() {
        match character {
            DESTINATION_OPEN => depth += 1,
            DESTINATION_CLOSE => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return index;
        }
    }
    after.len()
}

fn target_of(destination: &str) -> String {
    let first = destination.split_whitespace().next().unwrap_or_default();
    first.trim_matches(AUTOLINK_BRACKETS).to_owned()
}

fn link_targets(line: &str) -> Vec<String> {
    let mut targets = Vec::new();
    let mut rest = line;
    while let Some(start) = rest.find(LINK_OPEN) {
        let after = &rest[start + LINK_OPEN.len()..];
        let end = destination_end(after);
        targets.push(target_of(&after[..end]));
        rest = after.get(end + DESTINATION_CLOSE.len_utf8()..).unwrap_or_default();
    }
    targets
}

fn without_link_destinations(text: &str) -> String {
    let mut plain = String::new();
    let mut rest = text;
    while let Some(start) = rest.find(LINK_OPEN) {
        plain.push_str(&rest[..start]);
        let after = &rest[start + LINK_OPEN.len()..];
        rest = after.get(destination_end(after) + DESTINATION_CLOSE.len_utf8()..).unwrap_or_default();
    }
    plain.push_str(rest);
    plain.replace(LINK_TEXT_OPEN, "")
}

fn heading_text(line: &str) -> Option<&str> {
    let line = line.trim_start();
    let hashes = line.chars().take_while(|character| *character == HEADING_MARK).count();
    let rest = line[hashes..].strip_prefix(' ')?;
    (1..=MAX_HEADING_LEVEL).contains(&hashes).then(|| rest.trim().trim_end_matches(HEADING_MARK).trim_end())
}

fn slug(heading: &str) -> String {
    without_link_destinations(heading)
        .to_lowercase()
        .chars()
        .filter_map(|character| match character {
            ' ' => Some(SLUG_SEPARATOR),
            kept if kept.is_alphanumeric() || SLUG_KEPT.contains(&kept) => Some(kept),
            _ => None,
        })
        .collect()
}

fn unique_anchor(slug: String, seen: &mut BTreeMap<String, usize>) -> String {
    let count = seen.entry(slug.clone()).or_insert(0);
    let anchor = if *count == 0 { slug } else { format!("{slug}{SLUG_SEPARATOR}{count}") };
    *count += 1;
    anchor
}

fn parse(content: &str) -> Parsed {
    let mut parsed = Parsed::default();
    let mut seen = BTreeMap::new();
    let mut fence: Option<&str> = None;
    for (index, line) in content.split(LINE_END).enumerate() {
        if let Some(marker) = fence_marker(line) {
            fence = match fence {
                Some(open) if open != marker => Some(open),
                Some(_) => None,
                None => Some(marker),
            };
            continue;
        }
        if fence.is_some() {
            continue;
        }
        if let Some(heading) = heading_text(line) {
            parsed.anchors.insert(unique_anchor(slug(heading), &mut seen));
        }
        let number = index + FIRST_LINE;
        parsed
            .links
            .extend(link_targets(&without_code_spans(line)).into_iter().map(|target| (number, target)));
    }
    parsed
}

fn resolve(document: &str, path: &str) -> Option<String> {
    let mut segments: Vec<&str> = Path::new(document)
        .parent()
        .map_or_default(|parent| parent.iter().filter_map(|part| part.to_str()).collect());
    for segment in path.split(PATH_SEPARATOR) {
        match segment {
            "" | CURRENT_SEGMENT => {}
            PARENT_SEGMENT => {
                segments.pop()?;
            }
            name => segments.push(name),
        }
    }
    Some(segments.join(&PATH_SEPARATOR.to_string()))
}

fn known_paths(files: &[String]) -> BTreeSet<String> {
    let mut known = BTreeSet::new();
    for file in files {
        let mut path = Path::new(file);
        known.insert(file.clone());
        while let Some(parent) = path.parent().filter(|parent| !parent.as_os_str().is_empty()) {
            known.insert(parent.to_string_lossy().into_owned());
            path = parent;
        }
    }
    known
}

fn is_external(target: &str) -> bool {
    EXTERNAL_MARKS.iter().any(|mark| target.contains(mark))
}

fn destination_of(document: &str, path: &str, target: &str) -> Result<String, String> {
    if path.is_empty() {
        return Ok(document.to_owned());
    }
    if path.starts_with(PATH_SEPARATOR) {
        return Err(format!("the link {target} is absolute, use a relative link"));
    }
    resolve(document, path)
        .ok_or_else(|| format!("the link {target} points to a file outside the repository"))
}

struct Context<'a> {
    known: BTreeSet<String>,
    parsed: BTreeMap<&'a str, Parsed>,
}

impl Context<'_> {
    fn link_problem(&self, document: &str, target: &str) -> Option<String> {
        if is_external(target) {
            return None;
        }
        let (path, anchor) = target.split_once(ANCHOR_MARK).unwrap_or((target, ""));
        let destination = match destination_of(document, path, target) {
            Ok(destination) => destination,
            Err(problem) => return Some(problem),
        };
        if !self.known.contains(&destination) {
            return Some(format!("the link {target} points to {destination}, which does not exist"));
        }
        let headings = self.parsed.get(destination.as_str())?;
        (!anchor.is_empty() && !headings.anchors.contains(anchor))
            .then(|| format!("the link {target} points to a heading that does not exist in {destination}"))
    }
}

pub fn problems(files: &[String], documents: &[(String, String)]) -> Vec<String> {
    let context = Context {
        known: known_paths(files),
        parsed: documents.iter().map(|(path, content)| (path.as_str(), parse(content))).collect(),
    };
    documents
        .iter()
        .flat_map(|(path, _)| {
            let links = &context.parsed[path.as_str()].links;
            let context = &context;
            links.iter().filter_map(move |(line, target)| {
                context.link_problem(path, target).map(|problem| format!("{path}:{line}: {problem}"))
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(documents: &[(&str, &str)], other_files: &[&str]) -> Vec<String> {
        let files: Vec<String> = documents
            .iter()
            .map(|(path, _)| *path)
            .chain(other_files.iter().copied())
            .map(str::to_owned)
            .collect();
        let documents: Vec<(String, String)> =
            documents.iter().map(|(path, content)| ((*path).to_owned(), (*content).to_owned())).collect();
        problems(&files, &documents)
    }

    #[test]
    fn accepts_links_to_files_directories_and_headings() {
        let documents = [
            ("README.md", "[a](docs/a.md) [b](docs/a.md#second-part) [c](docs/) [d](#top)\n\n# Top\n"),
            ("docs/a.md", "# A\n\n## Second part\n\n[back](../README.md#top) [code](../src/lib.rs)\n"),
        ];
        assert_eq!(check(&documents, &["src/lib.rs"]), Vec::<String>::new());
    }

    #[test]
    fn reports_a_missing_file_with_its_line() {
        let documents = [("docs/a.md", "text\n\n[gone](missing.md)\n")];
        assert_eq!(
            check(&documents, &[]),
            vec!["docs/a.md:3: the link missing.md points to docs/missing.md, which does not exist"]
        );
    }

    #[test]
    fn reports_a_missing_heading_in_this_and_in_another_file() {
        let documents = [("a.md", "# One\n[x](#two) [y](b.md#nope) [z](b.md#fine)\n"), ("b.md", "# Fine\n")];
        let found = check(&documents, &[]);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found[0].starts_with("a.md:2: the link #two"), "{}", found[0]);
        assert!(found[1].starts_with("a.md:2: the link b.md#nope"), "{}", found[1]);
    }

    #[test]
    fn follows_the_github_rules_for_heading_anchors() {
        let documents = [(
            "a.md",
            "# The `cargo xtask check` command (v2)\n# Same\n# Same\n# A [link](x.md) here\n\
             [1](#the-cargo-xtask-check-command-v2) [2](#same) [3](#same-1) [4](#a-link-here)\n",
        )];
        assert_eq!(check(&documents, &["x.md"]), Vec::<String>::new());
    }

    #[test]
    fn ignores_external_links_code_spans_and_fenced_code() {
        let documents = [(
            "a.md",
            "[web](https://example.org/x#y) [mail](mailto:a@b.c) `[no](gone.md)`\n```\n[no](gone.md)\n# Not a heading\n```\n[no](#not-a-heading)\n",
        )];
        let found = check(&documents, &[]);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].starts_with("a.md:6:"), "{}", found[0]);
    }

    #[test]
    fn keeps_a_fence_open_until_its_own_marker_closes_it() {
        let documents = [("a.md", "~~~\n```\n[no](gone.md)\n~~~\n[yes](gone.md)\n")];
        let found = check(&documents, &[]);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].starts_with("a.md:5:"), "{}", found[0]);
    }

    #[test]
    fn rejects_absolute_links_and_links_above_the_root() {
        let documents = [("a.md", "[x](/docs/a.md)\n[y](../outside.md)\n")];
        assert_eq!(check(&documents, &[]).len(), 2);
    }

    #[test]
    fn reads_titles_and_parentheses_in_destinations() {
        let documents = [("a.md", "[x](b.md \"title\") [y](<c.md>) [z](d(1).md)\n")];
        assert_eq!(check(&documents, &["b.md", "c.md", "d(1).md"]), Vec::<String>::new());
    }

    #[test]
    fn knows_markdown_files_whatever_their_case() {
        assert!(is_markdown("docs/a.md"));
        assert!(is_markdown("README.MD"));
        assert!(!is_markdown("docs/a.mdx"));
        assert!(!is_markdown("LICENSE"));
    }
}
