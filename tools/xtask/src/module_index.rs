use std::collections::HashMap;

use build_record::hex_encode;

use crate::XtaskError;
use kernel_image::{ByteReader, CUSTOM_SECTION_ID, module_sections};

const TYPE_SECTION_ID: u8 = 1;
const IMPORT_SECTION_ID: u8 = 2;
const FUNCTION_SECTION_ID: u8 = 3;
const GLOBAL_SECTION_ID: u8 = 6;
const EXPORT_SECTION_ID: u8 = 7;
const CODE_SECTION_ID: u8 = 10;
const FUNCTION_TYPE_FORM: u8 = 0x60;
const VECTORS_PER_FUNCTION_TYPE: usize = 2;
const KIND_FUNCTION: u8 = 0;
const KIND_TABLE: u8 = 1;
const KIND_MEMORY: u8 = 2;
const KIND_GLOBAL: u8 = 3;
const KIND_TAG: u8 = 4;
const GLOBAL_IMPORT_TYPE_BYTES: usize = 2;
const LIMITS_HAS_MAXIMUM: u64 = 1;
const NAME_SECTION: &str = "name";
const FUNCTION_NAMES_SUBSECTION: u8 = 1;
const GLOBAL_NAMES_SUBSECTION: u8 = 7;
const TRUNCATED: &str = "kernel remap: truncated module";
const IMPORT_PREFIX: &str = "import:";

pub struct ModuleIndex<'a> {
    pub wasm: &'a [u8],
    pub types: Vec<String>,
    pub func_imports: Vec<String>,
    pub global_imports: Vec<String>,
    pub func_names: HashMap<usize, String>,
    pub global_names: HashMap<usize, String>,
    pub function_count: usize,
    pub global_count: usize,
    pub bodies: Vec<(usize, usize)>,
}

fn read_name(reader: &mut ByteReader) -> Result<String, XtaskError> {
    let length = reader.uleb_usize()?;
    Ok(String::from_utf8_lossy(reader.take(length)?).into_owned())
}

fn skip_limits(reader: &mut ByteReader) -> Result<(), XtaskError> {
    let flags = reader.uleb()?;
    reader.uleb()?;
    if flags & LIMITS_HAS_MAXIMUM != 0 {
        reader.uleb()?;
    }
    Ok(())
}

impl<'a> ModuleIndex<'a> {
    fn empty(wasm: &'a [u8]) -> Self {
        Self {
            wasm,
            types: Vec::new(),
            func_imports: Vec::new(),
            global_imports: Vec::new(),
            func_names: HashMap::new(),
            global_names: HashMap::new(),
            function_count: 0,
            global_count: 0,
            bodies: Vec::new(),
        }
    }

    fn read_types(&mut self, reader: &mut ByteReader) -> Result<(), XtaskError> {
        for _ in 0..reader.uleb()? {
            let start = reader.position();
            if reader.u8()? != FUNCTION_TYPE_FORM {
                return Err(XtaskError::KernelFormat("kernel remap: only function types".to_owned()));
            }
            for _ in 0..VECTORS_PER_FUNCTION_TYPE {
                let length = reader.uleb_usize()?;
                reader.skip(length);
            }
            self.types.push(hex_encode(&self.wasm[start..reader.position()]));
        }
        Ok(())
    }

    fn read_import(&mut self, reader: &mut ByteReader) -> Result<(), XtaskError> {
        let name = format!("{}.{}", read_name(reader)?, read_name(reader)?);
        match reader.u8()? {
            KIND_FUNCTION => {
                reader.uleb()?;
                self.func_imports.push(name);
            }
            KIND_TABLE => {
                reader.skip(1);
                skip_limits(reader)?;
            }
            KIND_MEMORY => skip_limits(reader)?,
            KIND_GLOBAL => {
                reader.skip(GLOBAL_IMPORT_TYPE_BYTES);
                self.global_imports.push(name);
            }
            KIND_TAG => {
                reader.skip(1);
                reader.uleb()?;
            }
            _ => {}
        }
        Ok(())
    }

    fn read_names(&mut self, reader: &mut ByteReader, end: usize) -> Result<(), XtaskError> {
        if read_name(reader)? != NAME_SECTION {
            return Ok(());
        }
        while reader.position() < end {
            let subsection = reader.u8()?;
            let size = reader.uleb_usize()?;
            let next = reader.position() + size;
            let names = match subsection {
                FUNCTION_NAMES_SUBSECTION => Some(&mut self.func_names),
                GLOBAL_NAMES_SUBSECTION => Some(&mut self.global_names),
                _ => None,
            };
            if let Some(names) = names {
                for _ in 0..reader.uleb()? {
                    let index = reader.uleb_usize()?;
                    names.insert(index, read_name(reader)?);
                }
            }
            reader.set_position(next);
        }
        Ok(())
    }

    fn read_bodies(&mut self, reader: &mut ByteReader) -> Result<(), XtaskError> {
        for _ in 0..reader.uleb()? {
            let size = reader.uleb_usize()?;
            self.bodies.push((reader.position(), reader.position() + size));
            reader.skip(size);
        }
        Ok(())
    }

    fn read_exported_globals(
        reader: &mut ByteReader,
        exported: &mut HashMap<usize, String>,
    ) -> Result<(), XtaskError> {
        for _ in 0..reader.uleb()? {
            let name = read_name(reader)?;
            let kind = reader.u8()?;
            let target = reader.uleb_usize()?;
            if kind == KIND_GLOBAL {
                exported.insert(target, name);
            }
        }
        Ok(())
    }

    fn read_section(
        &mut self,
        id: u8,
        reader: &mut ByteReader,
        end: usize,
        exported: &mut HashMap<usize, String>,
    ) -> Result<(), XtaskError> {
        match id {
            TYPE_SECTION_ID => self.read_types(reader),
            IMPORT_SECTION_ID => {
                for _ in 0..reader.uleb()? {
                    self.read_import(reader)?;
                }
                Ok(())
            }
            FUNCTION_SECTION_ID => {
                self.function_count = reader.uleb_usize()?;
                Ok(())
            }
            GLOBAL_SECTION_ID => {
                self.global_count = reader.uleb_usize()?;
                Ok(())
            }
            EXPORT_SECTION_ID => Self::read_exported_globals(reader, exported),
            CODE_SECTION_ID => self.read_bodies(reader),
            CUSTOM_SECTION_ID => self.read_names(reader, end),
            _ => Ok(()),
        }
    }

    fn name_imports(&mut self, exported: HashMap<usize, String>) {
        for (position, name) in self.func_imports.iter().enumerate() {
            self.func_names.insert(position, format!("{IMPORT_PREFIX}{name}"));
        }
        for (position, name) in self.global_imports.iter().enumerate() {
            self.global_names.insert(position, format!("{IMPORT_PREFIX}{name}"));
        }
        for (position, name) in exported {
            self.global_names.entry(position).or_insert(name);
        }
        self.function_count += self.func_imports.len();
        self.global_count += self.global_imports.len();
    }
}

pub fn index_module(wasm: &[u8]) -> Result<ModuleIndex<'_>, XtaskError> {
    let mut index = ModuleIndex::empty(wasm);
    let mut exported = HashMap::new();
    for span in module_sections(wasm)? {
        let mut reader = ByteReader::new(wasm, TRUNCATED, span.payload);
        index.read_section(span.id, &mut reader, span.end, &mut exported)?;
    }
    index.name_imports(exported);
    Ok(index)
}
