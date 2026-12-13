use oxc::ast::ast::{
    ArrowFunctionExpression, BigIntLiteral, BindingPattern, Function, NumericLiteral, PropertyDefinition,
    PropertyKey, VariableDeclaration, VariableDeclarationKind, VariableDeclarator,
};
use oxc::ast_visit::{Visit, walk};
use oxc::semantic::ScopeFlags;

use crate::rust_source::{RustToken, code_tokens};
use crate::script::{ScriptSyntax, with_program};
use crate::source::{Language, is_test_file, language, line_of};

const SELF_EVIDENT_SCRIPT_NUMBERS: [&str; 2] = ["0", "1"];
const BIG_INTEGER_SUFFIX: char = 'n';
const CONSTANT_NAME_SEPARATOR: char = '_';
const CONSTANT_KEYWORDS: [&str; 2] = ["const", "static"];
const FUNCTION_KEYWORD: &str = "fn";
const FUNCTION_QUALIFIERS: [&str; 3] = ["unsafe", "async", "extern"];
const STRING_QUOTE: char = '"';
const CONSTANT_ITEM_PRECEDERS: [&str; 4] = [";", "}", "{", "]"];
const GENERIC_PARAMETER_PRECEDERS: [&str; 2] = ["<", ","];
const COLON_DISTANCE_FROM_CONSTANT: usize = 2;
const RANGE_DOT_DISTANCE: usize = 2;
const GENERIC_PARAMETER_ENDS: [&str; 2] = [",", ">"];
const VISIBILITY_KEYWORD: &str = "pub";
const ENUM_KEYWORD: &str = "enum";
const ATTRIBUTE_START: &str = "#";
const INNER_ATTRIBUTE_MARK: &str = "!";
const ATTRIBUTE_OPEN: &str = "[";
const BLOCK_OPEN: &str = "{";
const GROUP_OPEN: &str = "(";
const GROUP_CLOSE: &str = ")";
const ITEM_END: &str = ";";
const FIELD_DOT: &str = ".";
const ARGUMENT_SEPARATOR: &str = ",";
const CONFIGURATION: &str = "cfg";
const TEST_CONFIGURATION: &str = "test";
const ALL_CONFIGURATIONS: &str = "all";
const OPENERS: [&str; 3] = ["(", "[", "{"];
const CLOSERS: [&str; 3] = [")", "]", "}"];

type Tokens<'t, 'a> = &'t [RustToken<'a>];

fn text_at<'a>(tokens: &[RustToken<'a>], index: usize) -> Option<&'a str> {
    tokens.get(index).map(|token| token.text)
}

fn after_group(tokens: Tokens<'_, '_>, open: usize) -> usize {
    let mut depth = 0_usize;
    for (index, token) in tokens.iter().enumerate().skip(open) {
        if OPENERS.contains(&token.text) {
            depth += 1;
        } else if CLOSERS.contains(&token.text) {
            depth = depth.saturating_sub(1);
        }
        if depth == 0 {
            return index + 1;
        }
    }
    tokens.len()
}

fn after_first(tokens: Tokens<'_, '_>, from: usize, opener: &str) -> usize {
    tokens
        .iter()
        .skip(from)
        .position(|token| token.text == opener)
        .map_or(tokens.len(), |found| after_group(tokens, from + found))
}

fn after_statement(tokens: Tokens<'_, '_>, from: usize) -> usize {
    let mut index = from;
    while index < tokens.len() && tokens[index].text != ITEM_END {
        index = if OPENERS.contains(&tokens[index].text) { after_group(tokens, index) } else { index + 1 };
    }
    index + 1
}

fn after_block_item(tokens: Tokens<'_, '_>, from: usize) -> usize {
    let mut index = from;
    while index < tokens.len() {
        match tokens[index].text {
            ITEM_END => return index + 1,
            BLOCK_OPEN => {
                let end = after_group(tokens, index);
                return end + usize::from(text_at(tokens, end) == Some(ITEM_END));
            }
            text if OPENERS.contains(&text) => index = after_group(tokens, index),
            _ => index += 1,
        }
    }
    tokens.len()
}

fn is_function_ahead(tokens: Tokens<'_, '_>, keyword: usize) -> bool {
    let mut index = keyword + 1;
    while text_at(tokens, index)
        .is_some_and(|text| FUNCTION_QUALIFIERS.contains(&text) || text.starts_with(STRING_QUOTE))
    {
        index += 1;
    }
    text_at(tokens, index) == Some(FUNCTION_KEYWORD)
}

fn ends_with_visibility(tokens: Tokens<'_, '_>, before: usize) -> bool {
    match tokens[before].text {
        VISIBILITY_KEYWORD => true,
        GROUP_CLOSE => {
            let open = tokens[..before].iter().rposition(|token| token.text == GROUP_OPEN);
            open.and_then(|open| open.checked_sub(1))
                .is_some_and(|keyword| tokens[keyword].text == VISIBILITY_KEYWORD)
        }
        _ => false,
    }
}

fn is_item_boundary(tokens: Tokens<'_, '_>, index: usize) -> bool {
    index.checked_sub(1).is_none_or(|before| {
        CONSTANT_ITEM_PRECEDERS.contains(&tokens[before].text) || ends_with_visibility(tokens, before)
    })
}

fn is_constant_keyword(tokens: Tokens<'_, '_>, index: usize) -> bool {
    CONSTANT_KEYWORDS.contains(&tokens[index].text)
        && !is_function_ahead(tokens, index)
        && text_at(tokens, index + 1) != Some(BLOCK_OPEN)
}

fn starts_constant_item(tokens: Tokens<'_, '_>, index: usize) -> bool {
    is_constant_keyword(tokens, index) && is_item_boundary(tokens, index)
}

fn starts_generic_constant(tokens: Tokens<'_, '_>, index: usize) -> bool {
    let after_generic_opener =
        index.checked_sub(1).is_some_and(|before| GENERIC_PARAMETER_PRECEDERS.contains(&tokens[before].text));
    let names_parameter =
        tokens.get(index + COLON_DISTANCE_FROM_CONSTANT).is_some_and(|colon| colon.text == ":");
    CONSTANT_KEYWORDS.contains(&tokens[index].text) && after_generic_opener && names_parameter
}

fn after_generic_default(tokens: Tokens<'_, '_>, from: usize) -> usize {
    let mut index = from;
    while index < tokens.len() && !GENERIC_PARAMETER_ENDS.contains(&tokens[index].text) {
        index = if OPENERS.contains(&tokens[index].text) { after_group(tokens, index) } else { index + 1 };
    }
    index
}

fn after_visibility(tokens: Tokens<'_, '_>, from: usize) -> usize {
    if text_at(tokens, from) != Some(VISIBILITY_KEYWORD) {
        return from;
    }
    if text_at(tokens, from + 1) == Some(GROUP_OPEN) { after_group(tokens, from + 1) } else { from + 1 }
}

#[derive(Debug, Clone, Copy)]
struct Attribute {
    inner: bool,
    open: usize,
    end: usize,
}

fn attribute_at(tokens: Tokens<'_, '_>, index: usize) -> Option<Attribute> {
    if text_at(tokens, index) != Some(ATTRIBUTE_START) {
        return None;
    }
    let inner = text_at(tokens, index + 1) == Some(INNER_ATTRIBUTE_MARK);
    let open = index + 1 + usize::from(inner);
    (text_at(tokens, open) == Some(ATTRIBUTE_OPEN)).then(|| Attribute {
        inner,
        open,
        end: after_group(tokens, open),
    })
}

fn split_arguments<'t, 'a>(tokens: Tokens<'t, 'a>) -> Vec<Tokens<'t, 'a>> {
    let mut arguments = Vec::new();
    let (mut depth, mut start) = (0_usize, 0);
    for (index, token) in tokens.iter().enumerate() {
        if OPENERS.contains(&token.text) {
            depth += 1;
        } else if CLOSERS.contains(&token.text) {
            depth = depth.saturating_sub(1);
        } else if depth == 0 && token.text == ARGUMENT_SEPARATOR {
            arguments.push(&tokens[start..index]);
            start = index + 1;
        }
    }
    arguments.push(&tokens[start..]);
    arguments
}

fn call_arguments<'t, 'a>(tokens: Tokens<'t, 'a>, name: &str) -> Option<Tokens<'t, 'a>> {
    match tokens {
        [head, open, arguments @ .., close]
            if head.text == name && open.text == GROUP_OPEN && close.text == GROUP_CLOSE =>
        {
            Some(arguments)
        }
        _ => None,
    }
}

fn requires_test(predicate: Tokens<'_, '_>) -> bool {
    match predicate {
        [only] => only.text == TEST_CONFIGURATION,
        _ => call_arguments(predicate, ALL_CONFIGURATIONS)
            .is_some_and(|all| split_arguments(all).into_iter().any(requires_test)),
    }
}

fn is_test_attribute(tokens: Tokens<'_, '_>, attribute: Attribute) -> bool {
    let close = attribute.end.saturating_sub(1);
    let body = tokens.get(attribute.open + 1..close).unwrap_or_default();
    call_arguments(body, CONFIGURATION).is_some_and(requires_test)
}

fn after_test_item(tokens: Tokens<'_, '_>, from: usize) -> usize {
    let mut start = from;
    while let Some(attribute) = attribute_at(tokens, start) {
        start = attribute.end;
    }
    let item = after_visibility(tokens, start);
    if item < tokens.len() && is_constant_keyword(tokens, item) {
        after_statement(tokens, item)
    } else {
        after_block_item(tokens, start)
    }
}

fn is_field_access(tokens: Tokens<'_, '_>, index: usize) -> bool {
    let after_dot = index.checked_sub(1).is_some_and(|before| tokens[before].text == FIELD_DOT);
    let after_range =
        index.checked_sub(RANGE_DOT_DISTANCE).is_some_and(|before| tokens[before].text == FIELD_DOT);
    after_dot && !after_range
}

fn rust_numbers(content: &str) -> Vec<usize> {
    let tokens = code_tokens(content);
    let mut found = Vec::new();
    let mut index = 0;
    while index < tokens.len() {
        let token = tokens[index];
        index = if let Some(attribute) = attribute_at(&tokens, index) {
            if !is_test_attribute(&tokens, attribute) {
                attribute.end
            } else if attribute.inner {
                break;
            } else {
                after_test_item(&tokens, attribute.end)
            }
        } else if starts_constant_item(&tokens, index) {
            after_statement(&tokens, index)
        } else if starts_generic_constant(&tokens, index) {
            after_generic_default(&tokens, index)
        } else if token.text == ENUM_KEYWORD {
            after_first(&tokens, index, BLOCK_OPEN)
        } else {
            let reported = token.number.filter(|number| !number.is_self_evident());
            if reported.is_some() && !is_field_access(&tokens, index) {
                found.push(token.offset);
            }
            index + 1
        };
    }
    found
}

fn is_constant_name(name: &str) -> bool {
    let is_constant_character = |character: char| {
        character.is_ascii_uppercase() || character.is_ascii_digit() || character == CONSTANT_NAME_SEPARATOR
    };
    name.chars().any(|character| character.is_ascii_uppercase()) && name.chars().all(is_constant_character)
}

#[derive(Default)]
struct ScriptNumbers {
    function_depth: usize,
    constant_depth: usize,
    in_constant_declaration: bool,
    found: Vec<usize>,
}

impl ScriptNumbers {
    fn check(&mut self, offset: u32, digits: &str) {
        let named = self.function_depth == 0 && self.constant_depth > 0;
        if !named && !SELF_EVIDENT_SCRIPT_NUMBERS.contains(&digits) {
            self.found.push(offset as usize);
        }
    }
}

impl<'a> Visit<'a> for ScriptNumbers {
    fn visit_function(&mut self, function: &Function<'a>, flags: ScopeFlags) {
        self.function_depth += 1;
        walk::walk_function(self, function, flags);
        self.function_depth -= 1;
    }

    fn visit_arrow_function_expression(&mut self, function: &ArrowFunctionExpression<'a>) {
        self.function_depth += 1;
        walk::walk_arrow_function_expression(self, function);
        self.function_depth -= 1;
    }

    fn visit_variable_declaration(&mut self, declaration: &VariableDeclaration<'a>) {
        let outer = self.in_constant_declaration;
        self.in_constant_declaration = declaration.kind == VariableDeclarationKind::Const;
        walk::walk_variable_declaration(self, declaration);
        self.in_constant_declaration = outer;
    }

    fn visit_variable_declarator(&mut self, declarator: &VariableDeclarator<'a>) {
        let named = self.in_constant_declaration
            && matches!(&declarator.id, BindingPattern::BindingIdentifier(name) if is_constant_name(name.name.as_str()));
        self.constant_depth += usize::from(named);
        walk::walk_variable_declarator(self, declarator);
        self.constant_depth -= usize::from(named);
    }

    fn visit_property_definition(&mut self, definition: &PropertyDefinition<'a>) {
        let named = definition.r#static
            && matches!(&definition.key, PropertyKey::StaticIdentifier(name) if is_constant_name(name.name.as_str()));
        self.constant_depth += usize::from(named);
        walk::walk_property_definition(self, definition);
        self.constant_depth -= usize::from(named);
    }

    fn visit_numeric_literal(&mut self, literal: &NumericLiteral<'a>) {
        self.check(literal.span.start, &literal.value.to_string());
    }

    fn visit_big_int_literal(&mut self, literal: &BigIntLiteral<'a>) {
        self.check(literal.span.start, literal.value.as_str().trim_end_matches(BIG_INTEGER_SUFFIX));
    }
}

fn script_numbers(path: &str, content: &str) -> Result<Vec<usize>, ScriptSyntax> {
    with_program(path, content, |program| {
        let mut numbers = ScriptNumbers::default();
        numbers.visit_program(program);
        numbers.found
    })
}

pub fn magic_number_lines(path: &str, content: &str) -> Result<Vec<usize>, ScriptSyntax> {
    let offsets = match language(path) {
        _ if is_test_file(path) => Vec::new(),
        Some(Language::Rust) => rust_numbers(content),
        Some(Language::Script) => script_numbers(path, content)?,
        _ => Vec::new(),
    };
    Ok(offsets.into_iter().map(|offset| line_of(content, offset)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rust(content: &str) -> Vec<usize> {
        magic_number_lines("src/lib.rs", content).unwrap()
    }

    fn script(content: &str) -> Vec<usize> {
        magic_number_lines("tests/tool.js", content).unwrap()
    }

    #[test]
    fn finds_numbers_written_into_rust_code() {
        let source = "fn retry(count: u32) -> bool {\n    count > 3\n}\nfn wait() -> u64 { 30 * 60 }\n";
        assert_eq!(rust(source), vec![2, 4, 4]);
    }

    #[test]
    fn accepts_named_rust_constants_statics_and_enum_values() {
        let source = concat!(
            "const RETRIES: u32 = 3;\n",
            "static TABLE: [u8; 4] = [10, 20, 30, 40];\n",
            "const LIMIT: Duration = Duration::from_mins(30);\n",
            "pub(crate) const LEFT: u32 = 5;\n",
            "pub static mut RIGHT: u32 = 6;\n",
            "#[allow(dead_code)]\n",
            "const ATTRIBUTED: u32 = 7;\n",
            "enum Frame { Connect = 0x01, Data = 0x02 }\n",
            "impl Frame { const WIDTH: usize = 8; }\n",
            "fn retry(count: u32) -> bool { const LOCAL: u32 = 9; count > RETRIES }\n",
        );
        assert_eq!(rust(source), Vec::<usize>::new());
    }

    #[test]
    fn accepts_zero_and_one_and_tuple_fields() {
        let source = concat!(
            "fn next(pair: (u8, u8), index: usize) -> usize { index + 1 + usize::from(pair.0) + 0_usize }\n",
            "fn nested(t: ((u8, u8), (u8, u8, u8))) -> u8 { t.0.1 + t.1.2 + t.1.0 + t.2 }\n",
        );
        assert_eq!(rust(source), Vec::<usize>::new());
    }

    #[test]
    fn still_finds_numbers_after_a_range_or_a_method_call() {
        let source = "fn a() { for i in 0..5 {} }\nfn b(t: (u8,)) -> u8 { t.0 + t.1.max(7) }\n";
        assert_eq!(rust(source), vec![1, 2]);
    }

    #[test]
    fn accepts_zero_and_one_in_every_spelling() {
        let source = "fn a() -> u32 { 0x1 + 0b1 + 0o1 + 1_u8 as u32 + 0x0 + 1_000_u32.min(0) }\n";
        assert_eq!(rust(source), vec![1]);
        let source = "fn a() -> u32 { 0x1 + 0b1 + 0o1 + 1_u8 as u32 + 0x0 + 0_i64.min(1) as u32 }\n";
        assert_eq!(rust(source), Vec::<usize>::new());
    }

    #[test]
    fn accepts_zero_and_one_written_as_fractions() {
        assert_eq!(rust("fn unit() -> f64 { 1.0 - 0.0 }\nfn half() -> f64 { 0.5 }\n"), vec![2]);
    }

    #[test]
    fn checks_constant_functions_and_generic_parameters() {
        let source = concat!(
            "const fn double(value: u32) -> u32 { value * 2 }\n",
            "fn sized<const N: usize>(items: [u8; N]) -> usize { items.len() + 7 }\n",
        );
        assert_eq!(rust(source), vec![1, 2]);
    }

    #[test]
    fn accepts_constant_generic_defaults() {
        let source = concat!(
            "struct Buffer<const N: usize = 3>([u8; N]);\n",
            "struct Pair<T, const N: usize = { 2 + 2 }, const M: usize = 5>(T);\n",
            "fn sized<T, const N: usize>() {}\n",
            "impl<const N: usize> Buffer<N> { fn size() -> usize { 7 } }\n",
        );
        assert_eq!(rust(source), vec![4]);
    }

    #[test]
    fn does_not_swallow_code_after_a_constant_pointer_type() {
        let source = "fn p() -> *const u8 { q() }\nfn b() -> u32 { 42 }\nfn c(x: *const u8, y: *const u8) {}\nfn d() -> u32 { 43 }\n";
        assert_eq!(rust(source), vec![2, 4]);
    }

    #[test]
    fn does_not_swallow_code_after_a_constant_function() {
        let source = concat!(
            "const unsafe fn a() -> u32 { 7 }\n",
            "fn b() -> u32 { 42 }\n",
            "const extern \"C\" fn c() -> u32 { 8 }\n",
            "pub const unsafe extern \"C\" fn d() -> u32 { 9 }\n",
            "const async fn e() -> u32 { 10 }\n",
            "fn f() -> u32 { 43 }\n",
        );
        assert_eq!(rust(source), vec![1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn checks_the_inside_of_an_inline_constant_block() {
        let source = "fn a() -> u32 { const { 3 } }\nfn b() -> u32 { 42 }\n";
        assert_eq!(rust(source), vec![1, 2]);
    }

    #[test]
    fn skips_only_the_item_a_test_configuration_is_attached_to() {
        let source = concat!(
            "#[cfg(test)]\n",
            "use helper::value;\n",
            "fn a() -> u32 { 42 }\n",
            "#[cfg(test)]\n",
            "fn helper() -> u32 { 7 }\n",
            "fn b() -> u32 { 43 }\n",
            "#[cfg(test)]\n",
            "pub(crate) const FIXTURE: u32 = 8;\n",
            "fn c() -> u32 { 44 }\n",
            "#[cfg(test)]\n",
            "const fn fixture() -> u32 { 9 }\n",
            "fn d() -> u32 { 45 }\n",
            "#[cfg(test)]\n",
            "#[derive(Debug)]\n",
            "struct Sample([u8; 4], u32);\n",
            "fn e() -> u32 { 46 }\n",
            "#[cfg(test)]\n",
            "mod tests {\n    fn sample() -> u32 { 10 }\n}\n",
            "fn f() -> u32 { 47 }\n",
        );
        assert_eq!(rust(source), vec![3, 6, 9, 12, 16, 21]);
    }

    #[test]
    fn skips_a_test_configuration_that_combines_test_with_others() {
        let source = concat!(
            "#[cfg(all(test, unix))]\n",
            "mod tests {\n    fn sample() -> u32 { 10 }\n}\n",
            "#[cfg(all(unix, test))]\n",
            "fn helper() -> u32 { 11 }\n",
            "#[cfg(any(test, unix))]\n",
            "fn both() -> u32 { 12 }\n",
            "#[cfg(not(test))]\n",
            "fn production() -> u32 { 13 }\n",
        );
        assert_eq!(rust(source), vec![8, 10]);
    }

    #[test]
    fn stops_at_an_inner_test_configuration() {
        assert_eq!(rust("fn a() -> u32 { 42 }\n#![cfg(test)]\nfn b() -> u32 { 43 }\n"), vec![1]);
    }

    #[test]
    fn leaves_attributes_strings_and_tests_alone() {
        let source = concat!(
            "#[repr(align(8))]\n",
            "struct Aligned;\n",
            "fn text() -> &'static str { \"port 8080\" }\n",
            "#[cfg(test)]\n",
            "mod tests {\n    fn sample() -> u32 { 42 }\n}\n",
        );
        assert_eq!(rust(source), Vec::<usize>::new());
    }

    #[test]
    fn finds_numbers_written_into_script_code() {
        let source = "export function retry(count) {\n\treturn count > 3 || count === 10n;\n}\n";
        assert_eq!(script(source), vec![2, 2]);
    }

    #[test]
    fn accepts_script_constants_named_in_upper_snake_case() {
        let source = concat!(
            "const RETRIES = 3;\n",
            "const SIZES = [16, 32];\n",
            "const LIMIT = 10n;\n",
            "const _SHIFT_2 = 2;\n",
            "class Ring {\n\tstatic CAPACITY = 64;\n}\n",
            "export const retry = (count) => count > RETRIES || count === 0 || SIZES.length === 1;\n",
        );
        assert_eq!(script(source), Vec::<usize>::new());
    }

    #[test]
    fn checks_script_constants_that_are_not_named_constants() {
        let source = concat!(
            "const t = setTimeout(go, 5000);\n",
            "const s = `${42}`;\n",
            "const limit = 30;\n",
            "const [FIRST, SECOND] = [16, 32];\n",
            "const LIMIT = 8, other = 9;\n",
            "const lower_case = 10;\n",
            "const Mixed = 11;\n",
        );
        assert_eq!(script(source), vec![1, 2, 3, 4, 4, 5, 6, 7]);
    }

    #[test]
    fn checks_script_class_fields_that_are_not_named_constants() {
        let source = concat!(
            "class Ring {\n",
            "\tstatic CAPACITY = 64;\n",
            "\tstatic max = 5;\n",
            "\tsize = 6;\n",
            "\tstatic LIMITS = () => 7;\n",
            "}\n",
        );
        assert_eq!(script(source), vec![3, 4, 5]);
    }

    #[test]
    fn checks_constants_declared_inside_script_functions() {
        let source = "const twice = (value) => value * 2;\nfunction wait() {\n\tconst MINUTES = 30;\n\treturn MINUTES;\n}\n";
        assert_eq!(script(source), vec![1, 3]);
    }

    #[test]
    fn refuses_a_script_it_cannot_parse_instead_of_skipping_its_numbers() {
        let error = magic_number_lines("tests/tool.js", "const b = 42 + ;\n").unwrap_err();
        assert!(error.to_string().starts_with("tests/tool.js: cannot be parsed: "), "{error}");
    }

    #[test]
    fn reads_a_commonjs_script_with_a_top_level_return() {
        let source = "if (process.argv.length > 1) {\n\treturn;\n}\nconst a = 5;\n";
        assert_eq!(magic_number_lines("tests/tool.cjs", source).unwrap(), vec![4]);
    }

    #[test]
    fn leaves_script_tests_and_other_files_alone() {
        let none = Vec::<usize>::new();
        assert_eq!(magic_number_lines("tests/router.test.mjs", "const a = () => 42;\n").unwrap(), none);
        assert_eq!(magic_number_lines("kernel/abi.json", "{\"minimum\": 175}\n").unwrap(), none);
        assert_eq!(
            magic_number_lines("tools/server/tests/http.rs", "fn a() -> u16 { 404 }\n").unwrap(),
            none
        );
    }
}
