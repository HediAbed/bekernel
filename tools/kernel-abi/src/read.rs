use wasmparser::{
    CompositeInnerType, Export as WasmExport, ExternalKind, GlobalType, Import as WasmImport, MemoryType,
    Parser, Payload, RecGroup, RefType, TableType, TypeRef, ValType,
};

use crate::{AbiError, Export, Import, ItemType, KernelAbi, ValueType};

const MODULE_START: u64 = 0;

fn value_type(value: ValType) -> Result<ValueType, AbiError> {
    match value {
        ValType::I32 => Ok(ValueType::I32),
        ValType::I64 => Ok(ValueType::I64),
        ValType::F32 => Ok(ValueType::F32),
        ValType::F64 => Ok(ValueType::F64),
        ValType::V128 => Ok(ValueType::V128),
        ValType::Ref(reference) => reference_type(reference),
    }
}

fn reference_type(reference: RefType) -> Result<ValueType, AbiError> {
    if reference == RefType::FUNCREF {
        Ok(ValueType::FuncRef)
    } else if reference == RefType::EXTERNREF {
        Ok(ValueType::ExternRef)
    } else {
        Err(AbiError::UnsupportedType("typed reference"))
    }
}

fn value_types(values: &[ValType]) -> Result<Vec<ValueType>, AbiError> {
    values.iter().copied().map(value_type).collect()
}

fn table_item(table: &TableType) -> Result<ItemType, AbiError> {
    Ok(ItemType::Table {
        element: reference_type(table.element_type)?,
        minimum: table.initial,
        maximum: table.maximum,
        table64: table.table64,
        shared: table.shared,
    })
}

fn memory_item(memory: &MemoryType) -> ItemType {
    ItemType::Memory {
        minimum_pages: memory.initial,
        maximum_pages: memory.maximum,
        shared: memory.shared,
        memory64: memory.memory64,
        page_size_log2: memory.page_size_log2,
    }
}

fn global_item(global: &GlobalType) -> Result<ItemType, AbiError> {
    Ok(ItemType::Global {
        value: value_type(global.content_type)?,
        mutable: global.mutable,
        shared: global.shared,
    })
}

fn item_at(items: &[ItemType], kind: &'static str, index: u32) -> Result<ItemType, AbiError> {
    usize::try_from(index)
        .ok()
        .and_then(|position| items.get(position))
        .cloned()
        .ok_or(AbiError::MissingItem { kind, index })
}

#[derive(Default)]
struct ModuleReader {
    function_types: Vec<Option<ItemType>>,
    functions: Vec<u32>,
    tables: Vec<ItemType>,
    memories: Vec<ItemType>,
    globals: Vec<ItemType>,
    imports: Vec<Import>,
    exports: Vec<Export>,
}

impl ModuleReader {
    fn function(&self, type_index: u32) -> Result<ItemType, AbiError> {
        usize::try_from(type_index)
            .ok()
            .and_then(|index| self.function_types.get(index))
            .and_then(Clone::clone)
            .ok_or(AbiError::MissingItem { kind: "function type", index: type_index })
    }

    fn add_types(&mut self, group: RecGroup) -> Result<(), AbiError> {
        for sub_type in group.into_types() {
            let function = match sub_type.composite_type.inner {
                CompositeInnerType::Func(function) => Some(ItemType::Function {
                    params: value_types(function.params())?,
                    results: value_types(function.results())?,
                }),
                _ => None,
            };
            self.function_types.push(function);
        }
        Ok(())
    }

    fn imported_item(&mut self, reference: TypeRef) -> Result<ItemType, AbiError> {
        match reference {
            TypeRef::Func(type_index) | TypeRef::FuncExact(type_index) => {
                self.functions.push(type_index);
                self.function(type_index)
            }
            TypeRef::Table(table) => {
                let item = table_item(&table)?;
                self.tables.push(item.clone());
                Ok(item)
            }
            TypeRef::Memory(memory) => {
                let item = memory_item(&memory);
                self.memories.push(item.clone());
                Ok(item)
            }
            TypeRef::Global(global) => {
                let item = global_item(&global)?;
                self.globals.push(item.clone());
                Ok(item)
            }
            TypeRef::Tag(_) => Err(AbiError::UnsupportedType("tag")),
        }
    }

    fn add_import(&mut self, import: &WasmImport<'_>) -> Result<(), AbiError> {
        let item = self.imported_item(import.ty)?;
        self.imports.push(Import { module: import.module.to_owned(), name: import.name.to_owned(), item });
        Ok(())
    }

    fn exported_item(&self, kind: ExternalKind, index: u32) -> Result<ItemType, AbiError> {
        match kind {
            ExternalKind::Func | ExternalKind::FuncExact => {
                let position = usize::try_from(index).ok();
                let type_index = position
                    .and_then(|position| self.functions.get(position))
                    .ok_or(AbiError::MissingItem { kind: "function", index })?;
                self.function(*type_index)
            }
            ExternalKind::Table => item_at(&self.tables, "table", index),
            ExternalKind::Memory => item_at(&self.memories, "memory", index),
            ExternalKind::Global => item_at(&self.globals, "global", index),
            ExternalKind::Tag => Err(AbiError::UnsupportedType("tag")),
        }
    }

    fn add_export(&mut self, export: &WasmExport<'_>) -> Result<(), AbiError> {
        let item = self.exported_item(export.kind, export.index)?;
        self.exports.push(Export { name: export.name.to_owned(), item });
        Ok(())
    }

    fn read(&mut self, payload: Payload<'_>) -> Result<(), AbiError> {
        match payload {
            Payload::TypeSection(section) => section.into_iter().try_for_each(|group| self.add_types(group?)),
            Payload::ImportSection(section) => {
                section.into_imports().try_for_each(|import| self.add_import(&import?))
            }
            Payload::FunctionSection(section) => {
                self.functions
                    .extend(collected(section.into_iter().map(|index| index.map_err(AbiError::from)))?);
                Ok(())
            }
            Payload::TableSection(section) => {
                self.tables.extend(collected(section.into_iter().map(|table| table_item(&table?.ty)))?);
                Ok(())
            }
            Payload::MemorySection(section) => {
                self.memories.extend(collected(section.into_iter().map(|memory| Ok(memory_item(&memory?))))?);
                Ok(())
            }
            Payload::GlobalSection(section) => {
                self.globals.extend(collected(section.into_iter().map(|global| global_item(&global?.ty)))?);
                Ok(())
            }
            Payload::ExportSection(section) => {
                section.into_iter().try_for_each(|export| self.add_export(&export?))
            }
            _ => Ok(()),
        }
    }
}

fn collected<T>(items: impl Iterator<Item = Result<T, AbiError>>) -> Result<Vec<T>, AbiError> {
    items.collect()
}

pub fn read_abi(module: &[u8]) -> Result<KernelAbi, AbiError> {
    let mut reader = ModuleReader::default();
    for payload in Parser::new(MODULE_START).parse_all(module) {
        reader.read(payload?)?;
    }
    let abi = KernelAbi { imports: reader.imports, exports: reader.exports };
    abi.items()?;
    Ok(abi)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MODULE: &str = r#"
        (module
          (import "env" "memory" (memory 2 16))
          (import "env" "table" (table 1 funcref))
          (import "env" "flag" (global i32))
          (import "bekernel" "wasm_driver_net_send" (func (param i64 i64) (result i64)))
          (import "bekernel" "wasm_driver_console_size" (func (result i32)))
          (table (export "__indirect_function_table") 3 funcref)
          (memory (export "scratch") 1)
          (global (export "kw_prof") (mut i32) (i32.const 0))
          (func (export "_start"))
          (func (export "ret_from_fork") (param i64 i64))
          (export "send_again" (func 0))
          (export "flag_again" (global 0)))
    "#;

    fn abi() -> KernelAbi {
        read_abi(&wat::parse_str(MODULE).unwrap()).unwrap()
    }

    fn export(abi: &KernelAbi, name: &str) -> ItemType {
        abi.exports.iter().find(|export| export.name == name).unwrap().item.clone()
    }

    fn function(params: &[ValueType], results: &[ValueType]) -> ItemType {
        ItemType::Function { params: params.to_vec(), results: results.to_vec() }
    }

    #[test]
    fn reads_every_import_with_its_type() {
        let abi = abi();
        let items: Vec<_> = abi.imports.iter().map(|import| import.item.clone()).collect();
        assert_eq!(
            items,
            vec![
                ItemType::Memory {
                    minimum_pages: 2,
                    maximum_pages: Some(16),
                    shared: false,
                    memory64: false,
                    page_size_log2: None
                },
                ItemType::Table {
                    element: ValueType::FuncRef,
                    minimum: 1,
                    maximum: None,
                    table64: false,
                    shared: false
                },
                ItemType::Global { value: ValueType::I32, mutable: false, shared: false },
                function(&[ValueType::I64, ValueType::I64], &[ValueType::I64]),
                function(&[], &[ValueType::I32]),
            ]
        );
        assert_eq!(abi.function_imports("bekernel").count(), 2);
        assert_eq!(abi.function_imports("env").count(), 0);
    }

    #[test]
    fn counts_imported_items_before_the_defined_ones() {
        let abi = abi();
        assert_eq!(export(&abi, "_start"), function(&[], &[]));
        assert_eq!(export(&abi, "ret_from_fork"), function(&[ValueType::I64, ValueType::I64], &[]));
        assert_eq!(
            export(&abi, "__indirect_function_table"),
            ItemType::Table {
                element: ValueType::FuncRef,
                minimum: 3,
                maximum: None,
                table64: false,
                shared: false
            }
        );
        assert_eq!(
            export(&abi, "scratch"),
            ItemType::Memory {
                minimum_pages: 1,
                maximum_pages: None,
                shared: false,
                memory64: false,
                page_size_log2: None
            }
        );
        assert_eq!(
            export(&abi, "kw_prof"),
            ItemType::Global { value: ValueType::I32, mutable: true, shared: false }
        );
    }

    #[test]
    fn resolves_an_export_of_an_imported_item() {
        let abi = abi();
        assert_eq!(
            export(&abi, "send_again"),
            function(&[ValueType::I64, ValueType::I64], &[ValueType::I64])
        );
        assert_eq!(
            export(&abi, "flag_again"),
            ItemType::Global { value: ValueType::I32, mutable: false, shared: false }
        );
    }

    #[test]
    fn survives_a_round_trip_through_its_document() {
        let abi = abi();
        assert_eq!(KernelAbi::from_json(&abi.to_json().unwrap()).unwrap(), abi);
    }

    #[test]
    fn rejects_bytes_that_are_not_a_module() {
        assert!(matches!(read_abi(b"not wasm"), Err(AbiError::Module(_))));
    }

    #[test]
    fn rejects_a_module_that_imports_one_name_twice() {
        let twice = r#"(module (import "m" "f" (func)) (import "m" "f" (func (param i32))))"#;
        assert!(matches!(read_abi(&wat::parse_str(twice).unwrap()), Err(AbiError::Duplicate(_))));
    }
}
