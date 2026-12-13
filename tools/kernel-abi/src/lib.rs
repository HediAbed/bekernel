mod diff;
mod read;
mod sections;

use serde::{Deserialize, Serialize};

pub use diff::{AbiDifference, ItemName};
pub use read::read_abi;
pub use sections::{
    CMDLINE_SECTION, CustomSection, DATADISK_SECTION, GZIP_MAGIC, INITRD_SECTION, custom_sections,
};

#[derive(Debug, thiserror::Error)]
pub enum AbiError {
    #[error("the kernel module is not valid WebAssembly: {0}")]
    Module(#[from] wasmparser::BinaryReaderError),
    #[error("the kernel module uses a {0} type, which the ABI model does not describe")]
    UnsupportedType(&'static str),
    #[error("the kernel module refers to {kind} {index}, which it does not define")]
    MissingItem { kind: &'static str, index: u32 },
    #[error("the kernel module has the {0} twice")]
    Duplicate(ItemName),
    #[error("the ABI file is not valid: {0}")]
    Document(#[from] serde_json::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ValueType {
    I32,
    I64,
    F32,
    F64,
    V128,
    FuncRef,
    ExternRef,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ItemType {
    Function {
        params: Vec<ValueType>,
        results: Vec<ValueType>,
    },
    Memory {
        minimum_pages: u64,
        maximum_pages: Option<u64>,
        shared: bool,
        memory64: bool,
        page_size_log2: Option<u32>,
    },
    Table {
        element: ValueType,
        minimum: u64,
        maximum: Option<u64>,
        table64: bool,
        shared: bool,
    },
    Global {
        value: ValueType,
        mutable: bool,
        shared: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Import {
    pub module: String,
    pub name: String,
    #[serde(flatten)]
    pub item: ItemType,
}

impl Import {
    #[must_use]
    pub fn item_name(&self) -> ItemName {
        ItemName::Import { module: self.module.clone(), name: self.name.clone() }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Export {
    pub name: String,
    #[serde(flatten)]
    pub item: ItemType,
}

impl Export {
    #[must_use]
    pub fn item_name(&self) -> ItemName {
        ItemName::Export { name: self.name.clone() }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KernelAbi {
    pub imports: Vec<Import>,
    pub exports: Vec<Export>,
}

impl KernelAbi {
    pub fn from_json(document: &str) -> Result<Self, AbiError> {
        Ok(serde_json::from_str(document)?)
    }

    pub fn to_json(&self) -> Result<String, AbiError> {
        let mut document = serde_json::to_string_pretty(self)?;
        document.push('\n');
        Ok(document)
    }

    pub fn function_imports(&self, module: &str) -> impl Iterator<Item = &Import> {
        self.imports
            .iter()
            .filter(move |import| import.module == module && matches!(import.item, ItemType::Function { .. }))
    }
}
