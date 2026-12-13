use std::collections::BTreeMap;
use std::fmt;

use crate::{AbiError, ItemType, KernelAbi};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum ItemName {
    Import { module: String, name: String },
    Export { name: String },
}

impl fmt::Display for ItemName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Import { module, name } => write!(formatter, "import {name} of the module {module}"),
            Self::Export { name } => write!(formatter, "export {name}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AbiDifference {
    Added(ItemName),
    Removed(ItemName),
    Changed(ItemName),
}

impl fmt::Display for AbiDifference {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Added(item) => write!(formatter, "the {item} was added"),
            Self::Removed(item) => write!(formatter, "the {item} was removed"),
            Self::Changed(item) => write!(formatter, "the {item} changed its type"),
        }
    }
}

type Items<'a> = BTreeMap<ItemName, &'a ItemType>;

impl KernelAbi {
    pub(crate) fn items(&self) -> Result<Items<'_>, AbiError> {
        let imports = self.imports.iter().map(|import| (import.item_name(), &import.item));
        let exports = self.exports.iter().map(|export| (export.item_name(), &export.item));
        let mut items = Items::new();
        for (name, item) in imports.chain(exports) {
            if items.insert(name.clone(), item).is_some() {
                return Err(AbiError::Duplicate(name));
            }
        }
        Ok(items)
    }

    pub fn differences_to(&self, actual: &Self) -> Result<Vec<AbiDifference>, AbiError> {
        let recorded = self.items()?;
        let actual = actual.items()?;
        let mut differences = Vec::new();
        for (name, item) in &recorded {
            match actual.get(name) {
                None => differences.push(AbiDifference::Removed(name.clone())),
                Some(other) if other != item => differences.push(AbiDifference::Changed(name.clone())),
                Some(_) => {}
            }
        }
        let added = actual.keys().filter(|name| !recorded.contains_key(*name));
        differences.extend(added.cloned().map(AbiDifference::Added));
        Ok(differences)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Export, Import, ValueType};

    fn function(params: &[ValueType]) -> ItemType {
        ItemType::Function { params: params.to_vec(), results: vec![] }
    }

    fn import(module: &str, name: &str, item: ItemType) -> Import {
        Import { module: module.into(), name: name.into(), item }
    }

    fn import_name(module: &str, name: &str) -> ItemName {
        ItemName::Import { module: module.into(), name: name.into() }
    }

    fn abi(imports: &[(&str, ItemType)], exports: &[(&str, ItemType)]) -> KernelAbi {
        KernelAbi {
            imports: imports.iter().map(|(name, item)| import("bekernel", name, item.clone())).collect(),
            exports: exports
                .iter()
                .map(|(name, item)| Export { name: (*name).into(), item: item.clone() })
                .collect(),
        }
    }

    #[test]
    fn equal_abis_have_no_differences() {
        let recorded = abi(&[("net_send", function(&[ValueType::I64]))], &[("_start", function(&[]))]);
        assert_eq!(recorded.differences_to(&recorded.clone()).unwrap(), vec![]);
    }

    #[test]
    fn names_added_removed_and_retyped_items() {
        let recorded = abi(
            &[("net_send", function(&[ValueType::I64])), ("fb_init", function(&[]))],
            &[("_start", function(&[]))],
        );
        let actual = abi(
            &[("net_send", function(&[ValueType::I32])), ("gpu_init", function(&[]))],
            &[("_start", function(&[])), ("kw_resume", function(&[]))],
        );
        assert_eq!(
            recorded.differences_to(&actual).unwrap(),
            vec![
                AbiDifference::Removed(import_name("bekernel", "fb_init")),
                AbiDifference::Changed(import_name("bekernel", "net_send")),
                AbiDifference::Added(import_name("bekernel", "gpu_init")),
                AbiDifference::Added(ItemName::Export { name: "kw_resume".into() }),
            ]
        );
    }

    #[test]
    fn sees_a_change_in_a_memory_limit() {
        let memory = |maximum_pages| ItemType::Memory {
            minimum_pages: 1,
            maximum_pages,
            shared: true,
            memory64: true,
            page_size_log2: None,
        };
        let recorded = abi(&[("memory", memory(Some(2)))], &[]);
        let actual = abi(&[("memory", memory(Some(4)))], &[]);
        assert_eq!(
            recorded.differences_to(&actual).unwrap(),
            vec![AbiDifference::Changed(import_name("bekernel", "memory"))]
        );
    }

    #[test]
    fn keeps_names_with_dots_apart() {
        let dotted_module = KernelAbi { imports: vec![import("a.b", "c", function(&[]))], exports: vec![] };
        let dotted_name = KernelAbi { imports: vec![import("a", "b.c", function(&[]))], exports: vec![] };
        assert_eq!(dotted_module.differences_to(&dotted_name).unwrap().len(), 2);
    }

    #[test]
    fn refuses_an_abi_that_imports_one_name_twice() {
        let twice = abi(&[("net_send", function(&[])), ("net_send", function(&[ValueType::I32]))], &[]);
        assert!(matches!(twice.differences_to(&twice.clone()), Err(AbiError::Duplicate(_))));
    }
}
