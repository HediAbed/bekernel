#![allow(clippy::print_stdout)]

use std::collections::BTreeMap;
use std::env;
use std::ffi::OsStr;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

const WORKSPACE_ROOT: &str = "../..";
const PATCH_DIRECTORY: &str = "kernel/patches/linux";
const PATCH_EXTENSION: &str = "patch";
const HEADER_TREE: &str = "kernel-header";
const GIT: &str = "git";
const GIT_INIT: [&str; 2] = ["init", "--quiet"];
const GIT_APPLY: &str = "apply";
const NO_GIT_CONFIGURATION: &str = "/dev/null";
const GIT_CONFIGURATION_VARIABLES: [&str; 2] = ["GIT_CONFIG_GLOBAL", "GIT_CONFIG_SYSTEM"];
const HEADER_PATH: &str = "arch/wasm/include/asm/kw_emu.h";
const GENERATED_FILE: &str = "header.rs";
const DEFINE: &str = "#define ";
const ENUM_KEYWORD: &str = "enum ";
const STRUCT_KEYWORD: &str = "struct ";
const ALIGNED_ATTRIBUTE: &str = "__attribute__((aligned(";
const QUALIFIERS: [&str; 2] = ["const", "volatile"];
const SCALAR_BYTES: [(&str, usize); 2] = [("uint64_t", 8), ("uint32_t", 4)];
const POINTER_BYTES: usize = 8;
const DIGIT_GROUP: usize = 3;
const SHIFT_OPERATOR: &str = "<<";
const PRODUCT_OPERATOR: &str = "*";
const INTEGER_SUFFIXES: [char; 4] = ['u', 'U', 'l', 'L'];

type Layouts = BTreeMap<String, Layout>;

#[derive(Debug, Clone)]
struct Layout {
    size: usize,
    align: usize,
    offsets: Vec<(String, usize)>,
}

fn problem(message: impl Into<String>) -> io::Error {
    io::Error::other(message.into())
}

fn patches(directory: &Path) -> io::Result<Vec<PathBuf>> {
    let listing = fs::read_dir(directory)
        .map_err(|error| problem(format!("{} could not be listed: {error}", directory.display())))?;
    let mut found = Vec::new();
    for entry in listing {
        let path = entry?.path();
        if path.extension().is_some_and(|extension| extension == PATCH_EXTENSION) {
            found.push(path);
        }
    }
    found.sort();
    Ok(found)
}

fn git(tree: &Path, arguments: &[&OsStr]) -> io::Result<()> {
    let mut command = Command::new(GIT);
    command.arg("-C").arg(tree).args(arguments);
    for variable in GIT_CONFIGURATION_VARIABLES {
        command.env(variable, NO_GIT_CONFIGURATION);
    }
    let output = command.output()?;
    if output.status.success() {
        return Ok(());
    }
    Err(problem(format!(
        "git {} failed in {}: {}",
        arguments.iter().map(|argument| argument.to_string_lossy()).collect::<Vec<_>>().join(" "),
        tree.display(),
        String::from_utf8_lossy(&output.stderr).trim()
    )))
}

fn kernel_header(patches: &[PathBuf], tree: &Path) -> io::Result<String> {
    if tree.exists() {
        fs::remove_dir_all(tree)?;
    }
    fs::create_dir_all(tree)?;
    git(tree, &GIT_INIT.map(OsStr::new))?;
    let only_the_header = format!("--include={HEADER_PATH}");
    for patch in patches {
        git(tree, &[OsStr::new(GIT_APPLY), OsStr::new(&only_the_header), patch.as_os_str()])?;
    }
    fs::read_to_string(tree.join(HEADER_PATH))
        .map_err(|error| problem(format!("no kernel patch yields {HEADER_PATH}: {error}")))
}

fn without_comments(text: &str) -> String {
    let mut result = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("/*") {
        result.push_str(&rest[..start]);
        let tail = &rest[start..];
        rest = tail.find("*/").map_or("", |end| &tail[end + "*/".len()..]);
    }
    result.push_str(rest);
    result
}

fn integer(token: &str) -> io::Result<u64> {
    token
        .trim_end_matches(INTEGER_SUFFIXES)
        .parse()
        .map_err(|_| problem(format!("{token} is not an integer in the kernel header")))
}

fn tokens(expression: &str) -> Vec<String> {
    let spaced = expression
        .replace('(', " ( ")
        .replace(')', " ) ")
        .replace(PRODUCT_OPERATOR, " * ")
        .replace(SHIFT_OPERATOR, " << ");
    spaced.split_whitespace().map(str::to_owned).collect()
}

struct Parser {
    tokens: Vec<String>,
    position: usize,
}

impl Parser {
    fn peek(&self) -> Option<&str> {
        self.tokens.get(self.position).map(String::as_str)
    }

    fn advance(&mut self) -> io::Result<String> {
        let token =
            self.tokens.get(self.position).cloned().ok_or_else(|| problem("the expression ends early"))?;
        self.position += 1;
        Ok(token)
    }

    fn atom(&mut self) -> io::Result<u64> {
        let token = self.advance()?;
        if token != "(" {
            return integer(&token);
        }
        let value = self.shift()?;
        match self.advance()?.as_str() {
            ")" => Ok(value),
            other => Err(problem(format!("expected a closing parenthesis, found {other}"))),
        }
    }

    fn product(&mut self) -> io::Result<u64> {
        let mut value = self.atom()?;
        while self.peek() == Some(PRODUCT_OPERATOR) {
            self.advance()?;
            value = value.checked_mul(self.atom()?).ok_or_else(|| problem("a product overflows"))?;
        }
        Ok(value)
    }

    fn shift(&mut self) -> io::Result<u64> {
        let mut value = self.product()?;
        while self.peek() == Some(SHIFT_OPERATOR) {
            self.advance()?;
            let amount = u32::try_from(self.product()?).map_err(|_| problem("a shift is too large"))?;
            value = value.checked_shl(amount).ok_or_else(|| problem("a shift is too large"))?;
        }
        Ok(value)
    }
}

fn evaluate(expression: &str) -> io::Result<u64> {
    let mut parser = Parser { tokens: tokens(expression), position: 0 };
    let value = parser.shift()?;
    match parser.peek() {
        None => Ok(value),
        Some(extra) => Err(problem(format!("{extra} follows the expression {expression}"))),
    }
}

fn definitions(text: &str) -> io::Result<Vec<(String, u64)>> {
    let mut found = Vec::new();
    for line in text.lines().filter_map(|line| line.trim_start().strip_prefix(DEFINE)) {
        if let Some((name, value)) = line.trim().split_once(char::is_whitespace) {
            found.push((name.to_owned(), evaluate(value)?));
        }
    }
    Ok(found)
}

fn braced<'a>(text: &'a str, keyword: &str) -> Vec<(&'a str, &'a str)> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find(keyword) {
        let after = &rest[start + keyword.len()..];
        rest = after;
        let Some((name, tail)) = after.split_once('{') else { break };
        if name.contains(';') || name.contains('(') {
            continue;
        }
        let Some((body, remainder)) = tail.split_once('}') else { break };
        found.push((name.trim(), body));
        rest = remainder;
    }
    found
}

fn enumerators(text: &str) -> io::Result<Vec<(String, u64)>> {
    let mut found = Vec::new();
    for (_, body) in braced(text, ENUM_KEYWORD) {
        let mut next = 0;
        for entry in body.split(',').map(str::trim).filter(|entry| !entry.is_empty()) {
            let (name, value) = match entry.split_once('=') {
                Some((name, value)) => (name.trim(), evaluate(value.trim())?),
                None => (entry, next),
            };
            found.push((name.to_owned(), value));
            next = value + 1;
        }
    }
    Ok(found)
}

fn alignment_attribute(declaration: &str) -> io::Result<(String, Option<usize>)> {
    let Some(start) = declaration.find(ALIGNED_ATTRIBUTE) else {
        return Ok((declaration.trim().to_owned(), None));
    };
    let after = &declaration[start + ALIGNED_ATTRIBUTE.len()..];
    let (number, _) = after.split_once(')').ok_or_else(|| problem("an aligned attribute is not closed"))?;
    let align = usize::try_from(integer(number.trim())?).map_err(|_| problem("an alignment is too large"))?;
    Ok((declaration[..start].trim().to_owned(), Some(align)))
}

fn dimensions(declaration: &str) -> io::Result<(String, Vec<usize>)> {
    let Some(first) = declaration.find('[') else {
        return Ok((declaration.to_owned(), Vec::new()));
    };
    let mut counts = Vec::new();
    for part in declaration[first..].split('[').skip(1) {
        let (number, _) = part.split_once(']').ok_or_else(|| problem("an array dimension is not closed"))?;
        counts
            .push(usize::try_from(integer(number.trim())?).map_err(|_| problem("a dimension is too large"))?);
    }
    Ok((declaration[..first].trim().to_owned(), counts))
}

fn element(type_name: &str, layouts: &Layouts) -> io::Result<(usize, usize)> {
    if let Some(known) = type_name.strip_prefix(STRUCT_KEYWORD) {
        let layout =
            layouts.get(known.trim()).ok_or_else(|| problem(format!("struct {known} is not defined yet")))?;
        return Ok((layout.size, layout.align));
    }
    SCALAR_BYTES
        .iter()
        .find(|(name, _)| *name == type_name)
        .map(|(_, bytes)| (*bytes, *bytes))
        .ok_or_else(|| problem(format!("the kernel header uses the unknown type {type_name}")))
}

fn without_qualifiers(words: &str) -> String {
    words.split_whitespace().filter(|word| !QUALIFIERS.contains(word)).collect::<Vec<_>>().join(" ")
}

fn field(declaration: &str, layouts: &Layouts) -> io::Result<(String, usize, usize)> {
    let (plain, attribute) = alignment_attribute(declaration)?;
    let (head, counts) = dimensions(&plain)?;
    let pointer = head.contains('*');
    let split = head
        .rfind(|character: char| !(character.is_alphanumeric() || character == '_'))
        .map_or(0, |at| at + 1);
    let (type_part, name) = head.split_at(split);
    let type_name = without_qualifiers(&type_part.replace('*', " "));
    let (size, align) = if pointer { (POINTER_BYTES, POINTER_BYTES) } else { element(&type_name, layouts)? };
    let total = counts.iter().product::<usize>() * size;
    Ok((name.to_owned(), total, attribute.map_or(align, |forced| forced.max(align))))
}

fn aligned_to(offset: usize, align: usize) -> usize {
    offset.div_ceil(align) * align
}

fn layout(body: &str, struct_align: Option<usize>, layouts: &Layouts) -> io::Result<Layout> {
    let mut offsets = Vec::new();
    let (mut end, mut strictest) = (0, 1);
    for declaration in body.split(';').map(str::trim).filter(|declaration| !declaration.is_empty()) {
        let (name, size, align) = field(declaration, layouts)?;
        let offset = aligned_to(end, align);
        offsets.push((name, offset));
        end = offset + size;
        strictest = strictest.max(align);
    }
    let align = struct_align.map_or(strictest, |forced| forced.max(strictest));
    Ok(Layout { size: aligned_to(end, align), align, offsets })
}

fn struct_alignment(text: &str, name: &str) -> io::Result<Option<usize>> {
    let marker = format!("{name} {{");
    let Some(start) = text.find(&marker) else { return Ok(None) };
    let after_body = text[start..].split_once('}').map_or("", |(_, tail)| tail);
    let declaration = after_body.split(';').next().unwrap_or("");
    Ok(alignment_attribute(declaration)?.1)
}

fn structures(text: &str) -> io::Result<Layouts> {
    let mut layouts = Layouts::new();
    for (name, body) in braced(text, STRUCT_KEYWORD) {
        let align = struct_alignment(text, &format!("{STRUCT_KEYWORD}{name}"))?;
        let computed = layout(body, align, &layouts)?;
        layouts.insert(name.to_owned(), computed);
    }
    Ok(layouts)
}

fn grouped(value: impl std::fmt::Display) -> String {
    let digits = value.to_string();
    let mut grouped = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(DIGIT_GROUP) {
            grouped.push('_');
        }
        grouped.push(digit);
    }
    grouped
}

fn render(values: &[(String, u64)], layouts: &Layouts) -> Result<String, std::fmt::Error> {
    let mut out = String::from("#[allow(dead_code)]\npub mod header {\n");
    for (name, value) in values {
        writeln!(out, "    pub const {name}: u64 = {};", grouped(*value))?;
    }
    for (name, layout) in layouts {
        writeln!(out, "    pub mod {name} {{")?;
        writeln!(out, "        pub const SIZE: usize = {};", grouped(layout.size))?;
        writeln!(out, "        pub const ALIGN: usize = {};", grouped(layout.align))?;
        writeln!(out, "        pub mod offset {{")?;
        for (field, offset) in &layout.offsets {
            writeln!(
                out,
                "            pub const {}: usize = {};",
                field.trim_start_matches('_').to_uppercase(),
                grouped(*offset)
            )?;
        }
        writeln!(out, "        }}\n    }}")?;
    }
    writeln!(out, "}}")?;
    Ok(out)
}

fn generated(header: &str) -> io::Result<String> {
    let text = without_comments(header);
    let mut values = definitions(&text)?;
    values.extend(enumerators(&text)?);
    render(&values, &structures(&text)?).map_err(|_| problem("the header constants could not be rendered"))
}

fn required_directory(variable: &str) -> io::Result<PathBuf> {
    env::var_os(variable).map(PathBuf::from).ok_or_else(|| problem(format!("{variable} is not set")))
}

fn main() -> io::Result<()> {
    let root = required_directory("CARGO_MANIFEST_DIR")?;
    let out = required_directory("OUT_DIR")?;
    let patch_directory = root.join(WORKSPACE_ROOT).join(PATCH_DIRECTORY);
    let header = kernel_header(&patches(&patch_directory)?, &out.join(HEADER_TREE))?;
    fs::write(out.join(GENERATED_FILE), generated(&header)?)?;
    println!("cargo::rerun-if-changed={}", patch_directory.display());
    Ok(())
}
