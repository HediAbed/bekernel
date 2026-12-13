use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use serde::Deserialize;

use crate::XtaskError;
use crate::workspace::Workspace;

const LAYOUT_DATA: &str = "emulator/state/layout.toml";
const RUST_OUTPUT: &str = "emulator/state/src/layout.rs";
const HOST_OUTPUT: &str = "host/core/src/kernel/counter_layout.rs";
const KINDS_REFERENCE: &str = "kinds";
const HOP_SEPARATOR: char = '.';
const COUNTER_BYTES: u64 = 8;
const OUTPUT_COUNT: usize = 2;
const HEX_PREFIX: &str = "0x";
const HEX_RADIX: u32 = 16;
const SMALL_VALUE_LIMIT: u64 = 0xffff_ffff;
const PRODUCTION_VARIANT: &str = "production";
const KIND_WORD_SEPARATOR: char = '_';
const DIGIT_GROUP: usize = 3;
const GROUPED_FROM_DIGITS: usize = 5;

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Value {
    Number(u64),
    Text(String),
}

#[derive(Debug, Deserialize)]
struct Kinds {
    names: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct TypeLayout {
    size: Option<u64>,
    align: Option<u64>,
    #[serde(default)]
    offsets: BTreeMap<String, u64>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Elements {
    Names(Vec<String>),
    Reference(String),
}

#[derive(Debug, Deserialize)]
struct ArrayField {
    field: String,
    name: String,
    elements: Elements,
}

#[derive(Debug, Deserialize)]
struct Group {
    via: Vec<String>,
    #[serde(rename = "type")]
    container: String,
    #[serde(default)]
    scalars: Vec<String>,
    #[serde(default)]
    arrays: Vec<ArrayField>,
}

#[derive(Debug, Deserialize)]
struct Host {
    link: Vec<String>,
    groups: Vec<Group>,
}

#[derive(Debug, Deserialize)]
struct Layout {
    values: BTreeMap<String, Value>,
    kinds: Kinds,
    types: BTreeMap<String, TypeLayout>,
    host: Host,
}

#[derive(Debug, Clone)]
struct ResolvedType {
    size: u64,
    align: u64,
    offsets: Vec<(String, u64)>,
}

fn number(name: &str, value: &Value) -> Result<u64, XtaskError> {
    match value {
        Value::Number(number) => Ok(*number),
        Value::Text(text) => text
            .strip_prefix(HEX_PREFIX)
            .and_then(|digits| u64::from_str_radix(digits, HEX_RADIX).ok())
            .ok_or_else(|| {
                XtaskError::LayoutData(format!("the value {name} is not a number or a hex string"))
            }),
    }
}

fn resolved(name: &str, layout: &TypeLayout) -> Result<ResolvedType, XtaskError> {
    let missing = |what: &str| XtaskError::LayoutData(format!("the type {name} has no {what}"));
    let mut offsets: Vec<(String, u64)> =
        layout.offsets.iter().map(|(field, offset)| (field.clone(), *offset)).collect();
    offsets.sort_by(|left, right| left.1.cmp(&right.1).then_with(|| left.0.cmp(&right.0)));
    Ok(ResolvedType {
        size: layout.size.ok_or_else(|| missing("size"))?,
        align: layout.align.ok_or_else(|| missing("align"))?,
        offsets,
    })
}

fn production_types(layout: &Layout) -> Result<Vec<(String, ResolvedType)>, XtaskError> {
    layout.types.iter().map(|(name, types)| Ok((name.clone(), resolved(name, types)?))).collect()
}

fn snake_case(name: &str) -> String {
    let mut result = String::new();
    for (index, character) in name.chars().enumerate() {
        if character.is_ascii_uppercase() && index > 0 {
            result.push(KIND_WORD_SEPARATOR);
        }
        result.push(character.to_ascii_lowercase());
    }
    result
}

fn camel_case(snake: &str) -> String {
    snake
        .split(KIND_WORD_SEPARATOR)
        .map(|word| {
            let mut characters = word.chars();
            characters.next().map_or_else(String::new, |first| {
                first.to_ascii_uppercase().to_string() + characters.as_str()
            })
        })
        .collect()
}

fn rust_number(value: u64) -> String {
    let digits = value.to_string();
    if digits.len() < GROUPED_FROM_DIGITS {
        return digits;
    }
    let mut grouped = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(DIGIT_GROUP) {
            grouped.push(KIND_WORD_SEPARATOR);
        }
        grouped.push(digit);
    }
    grouped
}

fn rust_name(name: &str) -> String {
    name.trim_start_matches(KIND_WORD_SEPARATOR).to_ascii_uppercase()
}

fn rust_value_type(value: u64) -> &'static str {
    if value <= SMALL_VALUE_LIMIT { "usize" } else { "u64" }
}

fn rust_types(out: &mut String, variant: &str, types: &[(String, ResolvedType)]) -> std::fmt::Result {
    writeln!(out, "pub mod {variant} {{")?;
    for (name, layout) in types {
        writeln!(out, "    pub mod {} {{", snake_case(name))?;
        writeln!(out, "        pub const SIZE: usize = {};", rust_number(layout.size))?;
        writeln!(out, "        pub const ALIGN: usize = {};", rust_number(layout.align))?;
        writeln!(out, "        pub mod offset {{")?;
        for (field, offset) in &layout.offsets {
            writeln!(out, "            pub const {}: usize = {};", rust_name(field), rust_number(*offset))?;
        }
        writeln!(out, "        }}")?;
        writeln!(out, "    }}")?;
    }
    writeln!(out, "}}")
}

fn rust_source(layout: &Layout) -> Result<String, XtaskError> {
    let mut out = String::new();
    render_rust(&mut out, layout)?;
    Ok(out)
}

fn render_rust(out: &mut String, layout: &Layout) -> Result<(), XtaskError> {
    writeln!(out, "pub mod values {{")?;
    for (name, value) in &layout.values {
        let value = number(name, value)?;
        writeln!(
            out,
            "    pub const {}: {} = {};",
            rust_name(name),
            rust_value_type(value),
            rust_number(value)
        )?;
    }
    writeln!(out, "}}")?;
    writeln!(out, "pub mod bytes {{")?;
    for (name, value) in &layout.values {
        if let Ok(byte) = u8::try_from(number(name, value)?) {
            writeln!(out, "    pub const {}: u8 = {byte};", rust_name(name))?;
        }
    }
    writeln!(out, "}}")?;
    writeln!(out, "pub mod kinds {{")?;
    writeln!(out, "    pub const COUNT: usize = {};", layout.kinds.names.len())?;
    for (number, name) in layout.kinds.names.iter().enumerate() {
        writeln!(out, "    pub const {}: u8 = {number};", name.to_ascii_uppercase())?;
    }
    writeln!(out, "}}")?;
    rust_types(out, PRODUCTION_VARIANT, &production_types(layout)?)?;
    writeln!(out, "#[macro_export]")?;
    writeln!(out, "macro_rules! assert_kind_numbers {{")?;
    writeln!(out, "    ($kind:ty) => {{")?;
    writeln!(out, "        const _: () = {{")?;
    writeln!(out, "            assert!(<$kind>::Generic as usize + 1 == $crate::layout::kinds::COUNT);")?;
    for name in &layout.kinds.names {
        writeln!(
            out,
            "            assert!(<$kind>::{} as u8 == $crate::layout::kinds::{});",
            camel_case(name),
            name.to_ascii_uppercase()
        )?;
    }
    writeln!(out, "        }};")?;
    writeln!(out, "    }};")?;
    writeln!(out, "}}")?;
    Ok(())
}

fn bad(message: String) -> XtaskError {
    XtaskError::LayoutData(message)
}

fn type_of<'a>(layout: &'a Layout, name: &str) -> Result<&'a TypeLayout, XtaskError> {
    layout.types.get(name).ok_or_else(|| bad(format!("the host table contains the unknown type {name}")))
}

fn field_offset(layout: &Layout, container: &str, field: &str) -> Result<u64, XtaskError> {
    type_of(layout, container)?
        .offsets
        .get(field)
        .copied()
        .ok_or_else(|| bad(format!("the type {container} has no field {field}")))
}

fn hop_offset(layout: &Layout, hop: &str) -> Result<u64, XtaskError> {
    let (container, field) = hop
        .split_once(HOP_SEPARATOR)
        .ok_or_else(|| bad(format!("the host path step {hop} is not Type.field")))?;
    field_offset(layout, container, field)
}

fn path_offset(layout: &Layout, hops: &[String]) -> Result<u64, XtaskError> {
    hops.iter().try_fold(0, |sum, hop| Ok(sum + hop_offset(layout, hop)?))
}

fn field_extent(layout: &Layout, container: &str, field: &str) -> Result<u64, XtaskError> {
    let start = field_offset(layout, container, field)?;
    let layout_of = type_of(layout, container)?;
    let end = layout_of
        .offsets
        .values()
        .copied()
        .filter(|offset| *offset > start)
        .min()
        .or(layout_of.size)
        .ok_or_else(|| bad(format!("the type {container} has no size")))?;
    Ok((end - start) / COUNTER_BYTES)
}

fn element_names(layout: &Layout, container: &str, array: &ArrayField) -> Result<Vec<String>, XtaskError> {
    let extent = field_extent(layout, container, &array.field)?;
    let slots = usize::try_from(extent).map_err(|_| bad(format!("the array {} is too long", array.field)))?;
    let names = match &array.elements {
        Elements::Names(names) => names.clone(),
        Elements::Reference(reference) if reference == KINDS_REFERENCE => layout.kinds.names.clone(),
        Elements::Reference(other) => {
            return Err(bad(format!("the host array {} refers to {other}", array.name)));
        }
    };
    let exact = matches!(array.elements, Elements::Names(_));
    if names.len() > slots || (exact && names.len() != slots) {
        return Err(bad(format!(
            "the host array {} contains {} names for {slots} slots of {container}.{}",
            array.name,
            names.len(),
            array.field
        )));
    }
    Ok(names)
}

fn group_slots(layout: &Layout, group: &Group) -> Result<Vec<(String, u64)>, XtaskError> {
    let base = path_offset(layout, &group.via)?;
    let mut slots = Vec::new();
    for scalar in &group.scalars {
        slots.push((scalar.clone(), base + field_offset(layout, &group.container, scalar)?));
    }
    for array in &group.arrays {
        let first = base + field_offset(layout, &group.container, &array.field)?;
        for (index, element) in (0..).zip(element_names(layout, &group.container, array)?) {
            slots.push((format!("{}_{element}", array.name), first + index * COUNTER_BYTES));
        }
    }
    Ok(slots)
}

fn host_slots(layout: &Layout) -> Result<Vec<(String, u64)>, XtaskError> {
    let mut slots = Vec::new();
    for group in &layout.host.groups {
        slots.extend(group_slots(layout, group)?);
    }
    Ok(slots)
}

fn render_host_source(layout: &Layout) -> Result<String, XtaskError> {
    let slots = host_slots(layout)?;
    let mut out = String::new();
    render_host(&mut out, layout, &slots)?;
    Ok(out)
}

fn render_host(out: &mut String, layout: &Layout, slots: &[(String, u64)]) -> Result<(), XtaskError> {
    let link = path_offset(layout, &layout.host.link)?;
    writeln!(out, "#[derive(Debug, Clone, Copy, PartialEq, Eq)]")?;
    writeln!(out, "pub struct CounterSlot {{")?;
    writeln!(out, "    pub name: &'static str,")?;
    writeln!(out, "    pub offset: usize,")?;
    writeln!(out, "}}")?;
    writeln!(out, "pub const CPU_LINK_OFFSET: usize = {};", rust_number(link))?;
    writeln!(out, "pub const COUNTER_SLOTS: [CounterSlot; {}] = [", slots.len())?;
    for (name, offset) in slots {
        writeln!(out, "    CounterSlot {{ name: \"{name}\", offset: {} }},", rust_number(*offset))?;
    }
    writeln!(out, "];")?;
    Ok(())
}

fn parse(data: &str) -> Result<Layout, XtaskError> {
    toml::from_str(data).map_err(|error| XtaskError::LayoutData(error.to_string()))
}

pub fn render(data: &str) -> Result<String, XtaskError> {
    rust_source(&parse(data)?)
}

pub fn render_host_table(data: &str) -> Result<String, XtaskError> {
    render_host_source(&parse(data)?)
}

fn read(path: &Path) -> Result<String, XtaskError> {
    fs::read_to_string(path).map_err(XtaskError::io(path))
}

fn outputs(workspace: &Workspace) -> Result<[(&'static str, String); OUTPUT_COUNT], XtaskError> {
    let data = read(&workspace.root.join(LAYOUT_DATA))?;
    Ok([(RUST_OUTPUT, render(&data)?), (HOST_OUTPUT, render_host_table(&data)?)])
}

pub fn generate(workspace: &Workspace) -> Result<(), XtaskError> {
    for (output, content) in outputs(workspace)? {
        let path = workspace.root.join(output);
        fs::write(&path, content).map_err(XtaskError::io(&path))?;
    }
    Ok(())
}

fn stale_problem(root: &Path, output: &str, content: &str) -> Option<String> {
    let path = root.join(output);
    match fs::read_to_string(&path) {
        Ok(actual) if actual == content => None,
        Ok(_) => Some(format!("{output} does not match {LAYOUT_DATA}, run cargo xtask layout")),
        Err(_) => Some(format!("{output} cannot be read, run cargo xtask layout")),
    }
}

pub fn problems(workspace: &Workspace) -> Result<Vec<String>, XtaskError> {
    Ok(outputs(workspace)?
        .iter()
        .filter_map(|(output, content)| stale_problem(&workspace.root, output, content))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
[values]
big = "0x8000000000000000"
small = 12

[kinds]
names = ["nop", "ldr8_i"]

[types.Cpu]
size = 100
align = 8

[types.Cpu.offsets]
second = 8
first = 0
priv = 16

[types.Inner]
size = 24
align = 8

[types.Inner.offsets]
hits = 0
by_kind = 8

[host]
link = ["Cpu.priv", "Inner.hits"]

[[host.groups]]
via = ["Cpu.priv"]
type = "Inner"
scalars = ["hits"]
arrays = [{ field = "by_kind", name = "kind", elements = "kinds" }]
"#;
    const BIG_VALUE: &str = "pub const BIG: u64 = 9_223_372_036_854_775_808;";
    const SMALL_VALUE: &str = "pub const SMALL: usize = 12;";

    #[test]
    fn writes_large_values_as_wide_integers_and_small_ones_as_sizes() {
        let generated = render(SAMPLE).unwrap();
        assert!(generated.contains(BIG_VALUE), "{generated}");
        assert!(generated.contains(SMALL_VALUE));
    }

    #[test]
    fn lists_offsets_in_memory_order() {
        let generated = render(SAMPLE).unwrap();
        let first = generated.find("pub const FIRST: usize = 0;").unwrap();
        let second = generated.find("pub const SECOND: usize = 8;").unwrap();
        assert!(first < second);
    }

    #[test]
    fn numbers_the_kinds_in_order_and_names_them_for_rust() {
        let generated = render(SAMPLE).unwrap();
        assert!(generated.contains("pub const LDR8_I: u8 = 1;"));
        assert!(generated.contains("<$kind>::Ldr8I as u8 == $crate::layout::kinds::LDR8_I"));
    }

    #[test]
    fn lists_every_host_counter_with_its_offset_from_the_cpu_block() {
        let generated = render_host_table(SAMPLE).unwrap();
        assert!(generated.contains("CounterSlot { name: \"hits\", offset: 16 },"), "{generated}");
        assert!(generated.contains("CounterSlot { name: \"kind_nop\", offset: 24 },"));
        assert!(generated.contains("CounterSlot { name: \"kind_ldr8_i\", offset: 32 },"));
        assert!(generated.contains("pub const CPU_LINK_OFFSET: usize = 16;"));
    }

    #[test]
    fn a_host_array_with_more_names_than_slots_is_refused() {
        let broken =
            SAMPLE.replace("names = [\"nop\", \"ldr8_i\"]", "names = [\"nop\", \"ldr8_i\", \"movi\"]");
        assert!(matches!(render_host_table(&broken), Err(XtaskError::LayoutData(_))));
    }

    #[test]
    fn a_host_path_through_an_unknown_field_is_refused() {
        let broken = SAMPLE.replace("scalars = [\"hits\"]", "scalars = [\"misses\"]");
        assert!(matches!(render_host_table(&broken), Err(XtaskError::LayoutData(_))));
    }

    #[test]
    fn a_generated_file_that_differs_or_is_missing_is_reported_stale() {
        let root = tempfile::tempdir().unwrap();
        assert!(stale_problem(root.path(), "layout.rs", "fresh").unwrap().contains("cannot be read"));
        fs::write(root.path().join("layout.rs"), "old").unwrap();
        assert!(stale_problem(root.path(), "layout.rs", "fresh").unwrap().contains("does not match"));
        fs::write(root.path().join("layout.rs"), "fresh").unwrap();
        assert_eq!(stale_problem(root.path(), "layout.rs", "fresh"), None);
    }

    #[test]
    fn a_type_without_a_size_is_refused() {
        let broken = SAMPLE.replace("size = 100\n", "");
        assert!(matches!(render(&broken), Err(XtaskError::LayoutData(_))));
    }

    #[test]
    fn a_value_that_is_not_a_number_is_refused() {
        let broken = SAMPLE.replace("\"0x8000000000000000\"", "\"big\"");
        assert!(matches!(render(&broken), Err(XtaskError::LayoutData(_))));
    }
}
