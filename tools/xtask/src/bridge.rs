use host_core::bridge::{Signature, Slot};
use kernel_abi::{Export, ItemType, KernelAbi, ValueType, read_abi};

use crate::XtaskError;
use crate::kernel_bundle::custom_section_bytes;
use crate::steps::Problems;

pub const SHARED_SECTION: &str = "bridge-shared";
pub const PRIVATE_SECTION: &str = "bridge-private";
const TABLE_IMPORT: &str = "__indirect_function_table";
const MAXIMUM_PAGES: u32 = 65536;
const NO_PAGES: u32 = 0;
const NOTIFY_ALL: u32 = u32::MAX;
const NANOSECONDS_PER_MILLISECOND: u64 = 1_000_000;

fn guest_limits(shared: bool) -> String {
    if shared { format!("{NO_PAGES} {MAXIMUM_PAGES} shared") } else { NO_PAGES.to_string() }
}

fn text(shared: bool) -> String {
    let guest = guest_limits(shared);
    format!(
        r#"(module
  (memory $guest (import "env" "guest") {guest})
  (memory $own (import "env" "own") {NO_PAGES})
  (memory $ring (import "env" "ring") {NO_PAGES} {MAXIMUM_PAGES} shared)
  (func (export "guest_to_own") (param $guest i32) (param $own i32) (param $length i32)
    (memory.copy $own $guest (local.get $own) (local.get $guest) (local.get $length)))
  (func (export "own_to_guest") (param $own i32) (param $guest i32) (param $length i32)
    (memory.copy $guest $own (local.get $guest) (local.get $own) (local.get $length)))
  (func (export "guest_to_ring") (param $ring i32) (param $guest i32) (param $length i32)
    (memory.copy $ring $guest (local.get $ring) (local.get $guest) (local.get $length)))
  (func (export "ring_load") (param $at i32) (result i32)
    (i32.atomic.load $ring (local.get $at)))
  (func (export "ring_store") (param $at i32) (param $value i32)
    (i32.atomic.store $ring (local.get $at) (local.get $value)))
  (func (export "ring_add") (param $at i32) (param $amount i32)
    (drop (i32.atomic.rmw.add $ring (local.get $at) (local.get $amount))))
  (func (export "ring_compare_exchange") (param $at i32) (param $expected i32) (param $replacement i32) (result i32)
    (i32.atomic.rmw.cmpxchg $ring (local.get $at) (local.get $expected) (local.get $replacement)))
  (func (export "ring_notify") (param $at i32)
    (drop (memory.atomic.notify $ring (local.get $at) (i32.const {NOTIFY_ALL}))))
  (func (export "ring_wait") (param $at i32) (param $expected i32) (param $timeout_ms i32)
    (drop (memory.atomic.wait32 $ring (local.get $at) (local.get $expected)
      (i64.mul (i64.extend_i32_u (local.get $timeout_ms)) (i64.const {NANOSECONDS_PER_MILLISECOND})))))
  (func (export "guest_raise") (param $at i32) (param $bits i32)
    (drop (i32.atomic.rmw.or $guest (local.get $at) (local.get $bits)))
    (drop (memory.atomic.notify $guest (local.get $at) (i32.const {NOTIFY_ALL}))))
)"#
    )
}

fn module(shared: bool) -> Result<Vec<u8>, XtaskError> {
    wat::parse_str(text(shared)).map_err(|error| XtaskError::Bridge(error.to_string()))
}

pub fn with_bridge_sections(machine: &[u8]) -> Result<Vec<u8>, XtaskError> {
    let mut bytes = machine.to_vec();
    bytes.extend(custom_section_bytes(SHARED_SECTION, &module(true)?));
    bytes.extend(custom_section_bytes(PRIVATE_SECTION, &module(false)?));
    Ok(bytes)
}

fn shape_matches(item: &ItemType, wanted: Signature) -> bool {
    let ItemType::Function { params, results } = item else { return false };
    let result_shape: &[ValueType] = if wanted.returns_word { &[ValueType::I32] } else { &[] };
    params.len() == wanted.params
        && params.iter().all(|param| *param == ValueType::I32)
        && results.as_slice() == result_shape
}

fn export_named<'a>(abi: &'a KernelAbi, name: &str) -> Option<&'a Export> {
    abi.exports.iter().find(|export| export.name == name)
}

fn slot_problems(variant: &str, abi: &KernelAbi) -> Problems {
    let mut problems: Problems = Vec::new();
    for slot in Slot::ALL {
        match export_named(abi, slot.name()) {
            None => problems.push(format!("the {variant} bridge does not export {}", slot.name())),
            Some(export) if !shape_matches(&export.item, slot.signature()) => {
                problems
                    .push(format!("the {variant} bridge exports {} with an unexpected type", slot.name()));
            }
            Some(_) => {}
        }
    }
    let known = |name: &str| Slot::ALL.iter().any(|slot| slot.name() == name);
    problems.extend(
        abi.exports.iter().filter(|export| !known(&export.name)).map(|export| {
            format!("the {variant} bridge exports {}, which the host does not use", export.name)
        }),
    );
    problems
}

pub fn problems(modules: &[(&str, &[u8])]) -> Result<Problems, XtaskError> {
    let mut problems: Problems = Vec::new();
    for (name, bytes) in modules {
        let abi = read_abi(bytes)?;
        let imports_table = abi
            .imports
            .iter()
            .any(|import| import.name == TABLE_IMPORT && matches!(import.item, ItemType::Table { .. }));
        if !imports_table {
            problems.push(format!("{name} does not import the function table {TABLE_IMPORT}"));
        }
    }
    for (variant, shared) in [(SHARED_SECTION, true), (PRIVATE_SECTION, false)] {
        problems.extend(slot_problems(variant, &read_abi(&module(shared)?)?));
    }
    Ok(problems)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guest_is_shared(abi: &KernelAbi) -> bool {
        abi.imports
            .iter()
            .find(|import| import.name == "guest")
            .is_some_and(|import| matches!(import.item, ItemType::Memory { shared: true, .. }))
    }

    #[test]
    fn both_variants_assemble_and_export_exactly_the_slots_the_machine_calls() {
        for shared in [true, false] {
            let abi = read_abi(&module(shared).unwrap()).unwrap();
            assert_eq!(slot_problems("test", &abi), Problems::new());
        }
    }

    #[test]
    fn only_the_shared_variant_imports_a_shared_guest_memory() {
        assert!(guest_is_shared(&read_abi(&module(true).unwrap()).unwrap()));
        assert!(!guest_is_shared(&read_abi(&module(false).unwrap()).unwrap()));
    }

    #[test]
    fn a_missing_slot_and_an_unknown_export_are_both_named() {
        let module = wat::parse_str("(module (func (export \"stray\")))").unwrap();
        let found = slot_problems("odd", &read_abi(&module).unwrap());
        assert!(found.iter().any(|line| line.contains("does not export guest_to_own")));
        assert!(found.iter().any(|line| line.contains("exports stray, which the host does not use")));
    }

    #[test]
    fn the_sections_are_appended_after_the_machine_module() {
        let machine = wat::parse_str("(module)").unwrap();
        let joined = with_bridge_sections(&machine).unwrap();
        assert!(joined.starts_with(&machine));
        assert!(joined.windows(SHARED_SECTION.len()).any(|window| window == SHARED_SECTION.as_bytes()));
        assert!(joined.windows(PRIVATE_SECTION.len()).any(|window| window == PRIVATE_SECTION.as_bytes()));
    }
}
