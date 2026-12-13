mod body;
mod leb;
mod patch;
mod remap;
mod sections;

pub use body::{Immediate, ImmediateKind, walk_body};
pub use leb::{ByteReader, ByteWriter};
pub use patch::{SMP_PATCH_SECTION, apply_kernel_patch, smp_kernel_from_bundle};
pub use remap::{DataRange, Remap, apply_remap, decode_remap, map_data};
pub use sections::{
    CODE_SECTION_ID, CUSTOM_SECTION_ID, CustomSection, SectionSpan, WASM_HEADER_BYTES, custom_section,
    module_sections,
};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ImageError {
    #[error("{0}")]
    Format(String),
}
