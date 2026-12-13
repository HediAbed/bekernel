use std::path::Path;

use oxc::allocator::Allocator;
use oxc::ast::ast::Program;
use oxc::parser::Parser;
use oxc::span::SourceType;

const COMMONJS_EXTENSION: &str = "cjs";
const JSX_EXTENSION: &str = "jsx";

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{path}: cannot be parsed: {message}")]
pub struct ScriptSyntax {
    path: String,
    message: String,
}

fn source_type(path: &str) -> SourceType {
    let extension = Path::new(path).extension().and_then(|extension| extension.to_str());
    match extension.map(str::to_ascii_lowercase).as_deref() {
        Some(COMMONJS_EXTENSION) => SourceType::cjs(),
        Some(JSX_EXTENSION) => SourceType::jsx(),
        _ => SourceType::mjs(),
    }
}

pub fn with_program<R>(
    path: &str,
    content: &str,
    read: impl FnOnce(&Program<'_>) -> R,
) -> Result<R, ScriptSyntax> {
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, content, source_type(path)).parse();
    match parsed.diagnostics.first() {
        Some(diagnostic) => Err(ScriptSyntax { path: path.to_owned(), message: diagnostic.to_string() }),
        None => Ok(read(&parsed.program)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn statements(path: &str, content: &str) -> Result<usize, ScriptSyntax> {
        with_program(path, content, |program| program.body.len())
    }

    #[test]
    fn reads_a_program_that_parses() {
        assert_eq!(statements("host/a.js", "const a = 1;\nexport { a };\n"), Ok(2));
    }

    #[test]
    fn refuses_a_program_that_does_not_parse() {
        let error = statements("host/a.js", "const a = ;\n").unwrap_err();
        assert!(error.to_string().starts_with("host/a.js: cannot be parsed: "), "{error}");
    }

    #[test]
    fn reads_a_commonjs_file_as_commonjs() {
        let source = "if (process.argv.length > 2) {\n\treturn;\n}\nmodule.exports = {};\n";
        assert!(statements("tests/tool.cjs", source).is_ok());
        assert!(statements("tests/tool.mjs", source).is_err());
    }
}
