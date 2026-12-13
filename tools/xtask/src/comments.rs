use crate::rust_source::comment_offsets;
use crate::script::{ScriptSyntax, with_program};
use crate::source::{LINE_END, Language, is_generated, language, line_of};

const HASH: char = '#';
const ESCAPE: char = '\\';
const TOML_TOKEN_STARTS: [char; 3] = [HASH, '"', '\''];
const TOML_STRING_DELIMITERS: [&str; 4] = ["\"\"\"", "'''", "\"", "'"];
const ESCAPING_QUOTE: char = '"';
const LEAN_LINE_COMMENT: &str = "--";
const LEAN_BLOCK_OPEN: &str = "/-";
const LEAN_BLOCK_CLOSE: &str = "-/";
const LEAN_QUOTED_QUOTE: &str = "'\"'";

fn script_comments(path: &str, content: &str) -> Result<Vec<usize>, ScriptSyntax> {
    with_program(path, content, |program| {
        program.comments.iter().map(|comment| comment.span.start as usize).collect()
    })
}

fn closed_string_length(body: &str, delimiter: &str) -> usize {
    let escapes = delimiter.starts_with(ESCAPING_QUOTE);
    let mut characters = body.char_indices();
    while let Some((position, character)) = characters.next() {
        if escapes && character == ESCAPE {
            characters.next();
        } else if body[position..].starts_with(delimiter) {
            return position + delimiter.len();
        }
    }
    body.len()
}

fn toml_string_length(text: &str) -> usize {
    TOML_STRING_DELIMITERS
        .iter()
        .find_map(|delimiter| {
            let body = text.strip_prefix(delimiter)?;
            Some(delimiter.len() + closed_string_length(body, delimiter))
        })
        .unwrap_or(text.len())
}

fn line_length(text: &str) -> usize {
    text.find(LINE_END).unwrap_or(text.len())
}

fn toml_comments(content: &str) -> Vec<usize> {
    let mut comments = Vec::new();
    let mut offset = 0;
    while let Some(position) = content[offset..].find(TOML_TOKEN_STARTS) {
        let token = &content[offset + position..];
        if token.starts_with(HASH) {
            comments.push(offset + position);
            offset += position + line_length(token);
        } else {
            offset += position + toml_string_length(token);
        }
    }
    comments
}

fn lean_block_length(text: &str) -> usize {
    let mut depth = 0_usize;
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        if rest.starts_with(LEAN_BLOCK_OPEN) {
            depth += 1;
            at += LEAN_BLOCK_OPEN.len();
        } else if rest.starts_with(LEAN_BLOCK_CLOSE) {
            depth -= 1;
            at += LEAN_BLOCK_CLOSE.len();
            if depth == 0 {
                return at;
            }
        } else {
            at += rest.chars().next().map_or(1, char::len_utf8);
        }
    }
    text.len()
}

fn lean_string_length(text: &str) -> usize {
    text.strip_prefix(ESCAPING_QUOTE)
        .map_or(text.len(), |body| ESCAPING_QUOTE.len_utf8() + closed_string_length(body, "\""))
}

fn lean_comments(content: &str) -> Vec<usize> {
    let mut comments = Vec::new();
    let mut at = 0;
    while at < content.len() {
        let rest = &content[at..];
        if rest.starts_with(LEAN_QUOTED_QUOTE) {
            at += LEAN_QUOTED_QUOTE.len();
        } else if rest.starts_with(ESCAPING_QUOTE) {
            at += lean_string_length(rest);
        } else if rest.starts_with(LEAN_BLOCK_OPEN) {
            comments.push(at);
            at += lean_block_length(rest);
        } else if rest.starts_with(LEAN_LINE_COMMENT) {
            comments.push(at);
            at += line_length(rest);
        } else {
            at += rest.chars().next().map_or(1, char::len_utf8);
        }
    }
    comments
}

fn ignore_list_comments(content: &str) -> Vec<usize> {
    let mut offset = 0;
    let mut comments = Vec::new();
    for line in content.split_inclusive(LINE_END) {
        if line.starts_with(HASH) {
            comments.push(offset);
        }
        offset += line.len();
    }
    comments
}

pub fn comment_lines(path: &str, content: &str) -> Result<Vec<usize>, ScriptSyntax> {
    let offsets = match language(path) {
        Some(Language::Rust) => comment_offsets(content),
        Some(Language::Script) => script_comments(path, content)?,
        Some(Language::Toml) => toml_comments(content),
        Some(Language::Lean) if !is_generated(path) => lean_comments(content),
        Some(Language::IgnoreList) => ignore_list_comments(content),
        Some(Language::Lean) | None => Vec::new(),
    };
    Ok(offsets.into_iter().map(|offset| line_of(content, offset)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(path: &str, content: &str) -> Vec<usize> {
        comment_lines(path, content).unwrap()
    }

    #[test]
    fn finds_rust_comments_of_every_kind() {
        let source = "fn a() {} // trailing\n/// doc\n/* block */ fn b() {}\n//! inner\n";
        assert_eq!(lines("src/lib.rs", source), vec![1, 2, 3, 4]);
    }

    #[test]
    fn leaves_rust_strings_attributes_and_urls_alone() {
        let source = concat!(
            "#![forbid(unsafe_code)]\n",
            "const URL: &str = \"https://example.invalid/a\";\n",
            "const RAW: &str = r#\"\n// inside a raw string\n\"#;\n",
            "const SLASHES: &str = \"// inside a string\";\n",
            "const QUOTE: char = '\"';\n",
        );
        assert_eq!(lines("src/lib.rs", source), Vec::<usize>::new());
    }

    #[test]
    fn finds_script_comments_and_spares_the_hashbang() {
        let source = "#!/usr/bin/env node\nconst a = 1; // trailing\n/* block */\nexport { a };\n";
        assert_eq!(lines("tests/boot.mjs", source), vec![2, 3]);
    }

    #[test]
    fn leaves_script_strings_templates_and_patterns_alone() {
        let source = concat!(
            "const url = \"https://example.invalid/a\";\n",
            "const template = `\n// inside a template\n`;\n",
            "const pattern = /\\/\\/ in a pattern/;\n",
            "export { url, template, pattern };\n",
        );
        assert_eq!(lines("tests/tool.js", source), Vec::<usize>::new());
    }

    #[test]
    fn finds_toml_comments_alone_and_after_a_value() {
        let source = "[package]\n# alone\nname = \"x\" # trailing\n#!not a shebang\n";
        assert_eq!(lines("Cargo.toml", source), vec![2, 3, 4]);
    }

    #[test]
    fn leaves_toml_strings_alone() {
        let source = concat!(
            "basic = \"a # b \\\" # c\"\n",
            "literal = 'a # b'\n",
            "empty = \"\"\n",
            "long = \"\"\"\n# inside a long string\n\"\"\"\n",
            "raw = '''\n# inside a raw string\n'''\n",
            "paths = ['''^target/''']\n",
        );
        assert_eq!(lines("deny.toml", source), Vec::<usize>::new());
    }

    #[test]
    fn finds_lean_comments_of_every_kind_even_nested() {
        let source = "def a := 1 -- trailing\n/-- doc -/\n/- outer /- inner -/ still outer -/\ndef b := 2\n";
        assert_eq!(lines("proofs/state/lean/State/Verification/Sign.lean", source), vec![1, 2, 3]);
    }

    #[test]
    fn leaves_lean_strings_and_quote_characters_alone() {
        let source = concat!(
            "def a := \"-- inside a string\"\n",
            "def b := \"escaped \\\" -- still inside\"\n",
            "def c := '\"'\n",
            "def d := \"/- not a block\"\n",
        );
        assert_eq!(lines("proofs/state/lean/State/Verification/Sign.lean", source), Vec::<usize>::new());
    }

    #[test]
    fn spares_generated_lean_but_not_handwritten_lean() {
        let source = "-- THIS FILE WAS AUTOMATICALLY GENERATED\n";
        assert_eq!(lines("proofs/state/lean/State/Extraction/Funs.lean", source), Vec::<usize>::new());
        assert_eq!(lines("proofs/state/lean/State/Assumptions/FunsExternal.lean", source), vec![1]);
    }

    #[test]
    fn finds_comments_in_an_ignore_list() {
        assert_eq!(lines(".gitignore", "/target/\n# build output\n"), vec![2]);
    }

    #[test]
    fn ignores_files_whose_language_it_does_not_know() {
        assert_eq!(lines("kernel/abi.json", "// not a comment in json\n"), Vec::<usize>::new());
        assert_eq!(lines("LICENSE", "# heading\n"), Vec::<usize>::new());
    }

    #[test]
    fn refuses_a_script_it_cannot_parse_instead_of_skipping_its_comments() {
        let error = comment_lines("tests/tool.js", "const a = ;\n// c\n").unwrap_err();
        assert!(error.to_string().starts_with("tests/tool.js: cannot be parsed: "), "{error}");
    }

    #[test]
    fn finds_comments_in_a_commonjs_script_with_a_top_level_return() {
        let source = "if (process.argv.length > 1) {\n\treturn;\n}\n// c\n";
        assert_eq!(lines("tests/tool.cjs", source), vec![4]);
    }
}
