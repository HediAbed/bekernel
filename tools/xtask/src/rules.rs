use std::path::Path;

use crate::comments::comment_lines;
use crate::numbers::magic_number_lines;
use crate::rust_source::unsafe_offsets;
use crate::script::ScriptSyntax;
use crate::source::{FIRST_LINE, Language, SCRIPT_EXTENSIONS, language, line_of};

const FORBIDDEN_EXTENSIONS: [(&str, &str); 4] =
    [("ts", "Typed script"), ("tsx", "Typed script"), ("mts", "Typed script"), ("cts", "Typed script")];
const FORBIDDEN_FILES: [&str; 11] = [
    "package.json",
    "package-lock.json",
    "npm-shrinkwrap.json",
    "pnpm-lock.yaml",
    "pnpm-workspace.yaml",
    "yarn.lock",
    "bun.lock",
    "bun.lockb",
    ".npmrc",
    "tsconfig.json",
    "jsconfig.json",
];
const FORBIDDEN_DIRECTORY: &str = "node_modules";
const SCRIPT_DIRECTORIES: [&str; 4] = ["host", "tests", "desktop/build", "kernel/build"];
const PATCH_EXTENSION: &str = "patch";
const EM_DASH: char = '\u{2014}';
const FORBIDDEN_MARKERS: [&str; 3] =
    [concat!("TO", "DO"), concat!("FIX", "ME"), concat!("Co-Authored", "-By")];
const UNSAFE_PATHS: [&str; 4] =
    ["devices/*/src/abi.rs", "emulator/*/src/abi.rs", "host/*/src/abi.rs", "tools/vm-host/src/abi.rs"];
const PATH_SEPARATOR: char = '/';
const SEGMENT_WILDCARD: &str = "*";

fn lowercase(text: Option<&std::ffi::OsStr>) -> Option<String> {
    text.and_then(|text| text.to_str()).map(str::to_ascii_lowercase)
}

fn path_problem(path: &str) -> Option<String> {
    let file = Path::new(path);
    if file.components().any(|component| component.as_os_str() == FORBIDDEN_DIRECTORY) {
        return Some(format!("{path}: the directory {FORBIDDEN_DIRECTORY} is not allowed"));
    }
    if lowercase(file.file_name()).is_some_and(|name| FORBIDDEN_FILES.contains(&name.as_str())) {
        return Some(format!("{path}: npm and TypeScript project files are not allowed"));
    }
    let extension = lowercase(file.extension())?;
    if let Some((_, language)) = FORBIDDEN_EXTENSIONS.iter().find(|(forbidden, _)| *forbidden == extension) {
        return Some(format!("{path}: {language} files are not allowed"));
    }
    let is_script = SCRIPT_EXTENSIONS.contains(&extension.as_str());
    let in_script_directory = SCRIPT_DIRECTORIES.iter().any(|directory| file.starts_with(directory));
    (is_script && !in_script_directory)
        .then(|| format!("{path}: JavaScript is only allowed in {}", SCRIPT_DIRECTORIES.join(", ")))
}

pub fn path_problems(paths: &[String]) -> Vec<String> {
    paths.iter().filter_map(|path| path_problem(path)).collect()
}

fn is_patch(path: &str) -> bool {
    lowercase(Path::new(path).extension()).is_some_and(|extension| extension == PATCH_EXTENSION)
}

fn line_problems(path: &str, line: &str) -> impl Iterator<Item = String> {
    let em_dash = line.contains(EM_DASH).then(|| "em dashes are not allowed".to_owned());
    let checks_markers = !is_patch(path);
    let markers = FORBIDDEN_MARKERS
        .iter()
        .filter(move |marker| checks_markers && line.contains(**marker))
        .map(|marker| format!("{marker} is not allowed"));
    em_dash.into_iter().chain(markers)
}

fn matches_path_pattern(path: &str, pattern: &str) -> bool {
    let (mut path, mut pattern) = (path.split(PATH_SEPARATOR), pattern.split(PATH_SEPARATOR));
    loop {
        match (path.next(), pattern.next()) {
            (None, None) => return true,
            (Some(segment), Some(expected)) if expected == SEGMENT_WILDCARD || expected == segment => {}
            _ => return false,
        }
    }
}

fn allows_unsafe(path: &str) -> bool {
    UNSAFE_PATHS.iter().any(|pattern| matches_path_pattern(path, pattern))
}

fn unsafe_problems(path: &str, content: &str) -> Vec<String> {
    if allows_unsafe(path) || language(path) != Some(Language::Rust) {
        return Vec::new();
    }
    let allowed = UNSAFE_PATHS.join(" and ");
    unsafe_offsets(content)
        .into_iter()
        .map(|offset| {
            format!("{path}:{}: unsafe code is allowed only in {allowed}", line_of(content, offset))
        })
        .collect()
}

fn located_problems(path: &str, found: Result<Vec<usize>, ScriptSyntax>, problem: &str) -> Vec<String> {
    match found {
        Ok(lines) => lines.into_iter().map(|line| format!("{path}:{line}: {problem}")).collect(),
        Err(error) => vec![error.to_string()],
    }
}

pub fn content_problems(path: &str, content: &str) -> Vec<String> {
    let comments = located_problems(path, comment_lines(path, content), "comments are not allowed");
    let numbers = located_problems(
        path,
        magic_number_lines(path, content),
        "numbers other than 0 and 1 must be named constants",
    );
    let text = content.lines().enumerate().flat_map(|(index, line)| {
        line_problems(path, line).map(move |problem| format!("{path}:{}: {problem}", index + FIRST_LINE))
    });
    let mut problems: Vec<String> =
        comments.into_iter().chain(numbers).chain(unsafe_problems(path, content)).chain(text).collect();
    problems.dedup();
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problems(paths: &[&str]) -> Vec<String> {
        path_problems(&paths.iter().map(|path| (*path).to_owned()).collect::<Vec<_>>())
    }

    #[test]
    fn accepts_rust_configuration_and_scripts_in_their_directories() {
        let accepted = [
            "tools/xtask/src/main.rs",
            "Cargo.toml",
            "tests/boot.mjs",
            "host/kernel/kernel.js",
            "kernel/abi.json",
        ];
        assert_eq!(problems(&accepted), Vec::<String>::new());
    }

    #[test]
    fn rejects_typed_scripts_whatever_their_case() {
        assert_eq!(problems(&["src/page/main.ts", "A.TS", "host/view.tsx", "host/a.ts"]).len(), 4);
    }

    #[test]
    fn accepts_markdown_files() {
        assert_eq!(problems(&["README.md", "docs/architecture.md", "PLAN.MD"]).len(), 0);
    }

    #[test]
    fn reports_em_dashes_in_markdown() {
        let content = format!("# Title\n\nA {EM_DASH} B\n");
        assert_eq!(content_problems("docs/a.md", &content), vec!["docs/a.md:3: em dashes are not allowed"]);
    }

    #[test]
    fn rejects_npm_project_files_wherever_they_are() {
        let rejected =
            ["package.json", "tools/pnpm-lock.yaml", "node_modules/x/index.js", ".npmrc", "bun.lock"];
        assert_eq!(problems(&rejected).len(), rejected.len());
    }

    #[test]
    fn rejects_scripts_outside_their_directories() {
        assert_eq!(problems(&["tools/xtask/helper.js", "tool.cjs", "view.jsx"]).len(), 3);
    }

    #[test]
    fn reports_comments_with_their_line() {
        let found = content_problems("src/lib.rs", "fn a() {}\nfn b() {} // why\n");
        assert_eq!(found, vec!["src/lib.rs:2: comments are not allowed"]);
    }

    #[test]
    fn reports_comments_in_handwritten_lean_but_not_in_the_generated_extraction() {
        let source = "def a := 1 -- why\n";
        let handwritten = "proofs/state/lean/State/Verification/Sign.lean";
        let generated = "proofs/state/lean/State/Extraction/Funs.lean";
        assert_eq!(
            content_problems(handwritten, source),
            vec![format!("{handwritten}:1: comments are not allowed")]
        );
        assert_eq!(content_problems(generated, source), Vec::<String>::new());
    }

    #[test]
    fn still_rejects_em_dashes_and_markers_in_generated_lean() {
        let generated = "proofs/state/lean/State/Extraction/Funs.lean";
        let source = format!("def a := 1\ndef b := \"{}\"\n", '\u{2014}');
        assert_eq!(content_problems(generated, &source).len(), 1);
    }

    #[test]
    fn reports_magic_numbers_with_their_line() {
        let found = content_problems("src/lib.rs", "fn a() -> u32 {\n    42\n}\n");
        assert_eq!(found, vec!["src/lib.rs:2: numbers other than 0 and 1 must be named constants"]);
    }

    #[test]
    fn keeps_unsafe_code_at_the_wasm_boundary() {
        let source = "pub fn call() { unsafe { run() } }\n";
        assert_eq!(content_problems("devices/input/src/abi.rs", source), Vec::<String>::new());
        assert_eq!(
            content_problems("devices/input/src/device.rs", source),
            vec![
                "devices/input/src/device.rs:1: unsafe code is allowed only in devices/*/src/abi.rs and emulator/*/src/abi.rs and host/*/src/abi.rs and tools/vm-host/src/abi.rs"
            ]
        );
        assert_eq!(content_problems("host/machine/src/abi.rs", source), Vec::<String>::new());
    }

    #[test]
    fn matches_the_unsafe_allowance_by_full_path() {
        for allowed in [
            "devices/input/src/abi.rs",
            "devices/net/src/abi.rs",
            "emulator/decode/src/abi.rs",
            "host/machine/src/abi.rs",
            "tools/vm-host/src/abi.rs",
        ] {
            assert!(allows_unsafe(allowed), "{allowed}");
        }
        for refused in [
            "tools/xtask/src/host.rs",
            "tools/server/src/abi.rs",
            "emulator/decode/src/decode.rs",
            "devices/input/src/host.rs",
            "devices/input/src/nested/abi.rs",
            "devices/input/abi.rs",
            "abi.rs",
            "devices/input/src/abi.rs/extra",
            "host/machine/src/machine.rs",
            "host/src/abi.rs",
        ] {
            assert!(!allows_unsafe(refused), "{refused}");
        }
    }

    #[test]
    fn reports_em_dashes_and_markers_in_any_text_file() {
        let content = format!("first\nsecond {EM_DASH} third\n{}: later\n", FORBIDDEN_MARKERS[0]);
        let found = content_problems("kernel/notes.json", &content);
        assert_eq!(found.len(), 2);
        assert!(found[0].starts_with("kernel/notes.json:2: em dashes"), "{}", found[0]);
        assert!(found[1].starts_with("kernel/notes.json:3: "), "{}", found[1]);
    }

    #[test]
    fn leaves_the_forbidden_markers_of_patch_files_alone_but_not_their_em_dashes() {
        let content = format!("+ * {}: upstream text\n+ a {EM_DASH} b\n", FORBIDDEN_MARKERS[0]);
        for patch in ["kernel/patches/linux/0022-x.patch", "kernel/patches/linux/0022-X.PATCH"] {
            let found = content_problems(patch, &content);
            assert_eq!(found.len(), 1, "{found:?}");
            assert!(found[0].starts_with(&format!("{patch}:2: em dashes")), "{}", found[0]);
        }
        assert_eq!(content_problems("kernel/notes.txt", &content).len(), 2);
    }

    #[test]
    fn reports_a_script_that_cannot_be_parsed_once() {
        let found = content_problems("tests/tool.js", "const a = ;\n// note\n");
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].starts_with("tests/tool.js: cannot be parsed: "), "{}", found[0]);
        let found = content_problems("tests/tool.js", "const b = 42 + ;\n");
        assert_eq!(found.len(), 1, "{found:?}");
    }

    #[test]
    fn keeps_every_path_under_the_rules() {
        for own in
            ["kernel/builder/tool.mjs", "kernel/linux-extra/tool.mjs", "kernel/tool.mjs", "kernel/abi.mjs"]
        {
            assert_eq!(problems(&[own]).len(), 1, "{own}");
        }
        for checked in ["kernel/builder/x.rs", "emulator/decode/src/lib.rs"] {
            assert_eq!(
                content_problems(checked, "fn a() {} // why\n"),
                vec![format!("{checked}:1: comments are not allowed")]
            );
        }
    }

    #[test]
    fn accepts_plain_text() {
        assert_eq!(
            content_problems("LICENSE", "Permission is hereby granted - free of charge.\n"),
            Vec::<String>::new()
        );
    }
}
