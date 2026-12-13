use std::path::Path;

const RUST_EXTENSIONS: [&str; 1] = ["rs"];
pub const SCRIPT_EXTENSIONS: [&str; 4] = ["js", "mjs", "cjs", "jsx"];
const TOML_EXTENSIONS: [&str; 1] = ["toml"];
const LEAN_EXTENSIONS: [&str; 1] = ["lean"];
const PROOF_ROOT: &str = "proofs";
const GENERATED_LEAN_DIRECTORY: &str = "Extraction";
const IGNORE_LISTS: [&str; 1] = [".gitignore"];
const SCRIPT_TEST_MARKER: &str = ".test.";
const TEST_DIRECTORY: &str = "tests";
pub const LINE_END: char = '\n';
pub const FIRST_LINE: usize = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    Rust,
    Script,
    Toml,
    Lean,
    IgnoreList,
}

pub fn language(path: &str) -> Option<Language> {
    let file = Path::new(path);
    let name = file.file_name()?.to_str()?;
    if IGNORE_LISTS.contains(&name) {
        return Some(Language::IgnoreList);
    }
    let extension = file.extension()?.to_str()?.to_ascii_lowercase();
    let extension = extension.as_str();
    if RUST_EXTENSIONS.contains(&extension) {
        Some(Language::Rust)
    } else if SCRIPT_EXTENSIONS.contains(&extension) {
        Some(Language::Script)
    } else if TOML_EXTENSIONS.contains(&extension) {
        Some(Language::Toml)
    } else if LEAN_EXTENSIONS.contains(&extension) {
        Some(Language::Lean)
    } else {
        None
    }
}

pub fn is_generated(path: &str) -> bool {
    let file = Path::new(path);
    let in_extraction = file.components().any(|part| part.as_os_str() == GENERATED_LEAN_DIRECTORY);
    let is_extraction_root = file.file_stem().is_some_and(|stem| stem == GENERATED_LEAN_DIRECTORY);
    language(path) == Some(Language::Lean)
        && file.starts_with(PROOF_ROOT)
        && (in_extraction || is_extraction_root)
}

pub fn is_test_file(path: &str) -> bool {
    is_script_test(path)
        || Path::new(path).components().skip(1).any(|part| part.as_os_str() == TEST_DIRECTORY)
}

fn is_script_test(path: &str) -> bool {
    Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.contains(SCRIPT_TEST_MARKER))
}

pub fn line_of(content: &str, offset: usize) -> usize {
    FIRST_LINE + content[..offset].matches(LINE_END).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_languages_by_extension_whatever_its_case() {
        assert_eq!(language("src/LIB.RS"), Some(Language::Rust));
        assert_eq!(language("host/kernel/kernel.js"), Some(Language::Script));
        assert_eq!(language("tests/boot.mjs"), Some(Language::Script));
        assert_eq!(language("tests/tool.cjs"), Some(Language::Script));
        assert_eq!(language("tests/view.jsx"), Some(Language::Script));
        assert_eq!(language("Cargo.toml"), Some(Language::Toml));
        assert_eq!(language(".gitignore"), Some(Language::IgnoreList));
        assert_eq!(language("kernel/abi.json"), None);
        assert_eq!(language("LICENSE"), None);
    }

    #[test]
    fn knows_lean_sources_and_which_of_them_are_generated() {
        assert_eq!(language("proofs/state/lean/State/Verification/Sign.lean"), Some(Language::Lean));
        assert!(is_generated("proofs/state/lean/State/Extraction/Funs.lean"));
        assert!(is_generated("proofs/state/lean/State/Extraction.lean"));
        assert!(!is_generated("proofs/state/lean/State/Verification/Sign.lean"));
        assert!(!is_generated("proofs/state/lean/State/Assumptions/FunsExternal.lean"));
        assert!(!is_generated("elsewhere/Extraction/Funs.lean"));
        assert!(!is_generated("proofs/state/lean/State/Extraction/notes.toml"));
    }

    #[test]
    fn tells_test_files_from_other_sources() {
        assert!(is_test_file("tests/devices/memory.test.mjs"));
        assert!(is_test_file("tools/server/tests/integration/http.rs"));
        assert!(!is_test_file("tests/checks/kernel-imports-match-host.mjs"));
        assert!(!is_test_file("tests/browser/run.mjs"));
        assert!(!is_test_file("host/kernel/test.ts"));
        assert!(!is_test_file("tools/build-record/src/pins.rs"));
    }

    #[test]
    fn counts_lines_from_one() {
        assert_eq!(line_of("a\nb\nc", 0), 1);
        assert_eq!(line_of("a\nb\nc", 4), 3);
    }
}
