use std::collections::BTreeMap;

pub const STDIN: u32 = 0;
pub const STDOUT: u32 = 1;
pub const STDERR: u32 = 2;
pub const ROOT: u32 = 3;
pub const FIRST_OPENED: u32 = 4;
pub const MAX_OPEN_FILES: usize = 1024;
pub const ROOT_NAME: &[u8] = b"/";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenFile {
    pub index: u32,
    pub length: u64,
    pub position: u64,
}

impl OpenFile {
    #[must_use]
    pub fn remaining(&self) -> u64 {
        self.length - self.position
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum Kind {
    Stdin = 0,
    Stdout = 1,
    Stderr = 2,
    Root = 3,
    File = 4,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Descriptor {
    Stdin,
    Stdout,
    Stderr,
    Root,
    File(OpenFile),
}

impl Descriptor {
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self {
            Self::Stdin => Kind::Stdin,
            Self::Stdout => Kind::Stdout,
            Self::Stderr => Kind::Stderr,
            Self::Root => Kind::Root,
            Self::File(_) => Kind::File,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Descriptors {
    table: BTreeMap<u32, Descriptor>,
}

impl Default for Descriptors {
    fn default() -> Self {
        let table = [
            (STDIN, Descriptor::Stdin),
            (STDOUT, Descriptor::Stdout),
            (STDERR, Descriptor::Stderr),
            (ROOT, Descriptor::Root),
        ];
        Self { table: BTreeMap::from(table) }
    }
}

impl Descriptors {
    #[must_use]
    pub fn get(&self, descriptor: u32) -> Option<Descriptor> {
        self.table.get(&descriptor).copied()
    }

    pub fn entries(&self) -> impl Iterator<Item = (u32, Descriptor)> + '_ {
        self.table.iter().map(|(number, descriptor)| (*number, *descriptor))
    }

    pub fn insert_file(&mut self, descriptor: u32, file: OpenFile) {
        self.table.insert(descriptor, Descriptor::File(file));
    }

    #[must_use]
    pub fn open_files(&self) -> usize {
        self.table.range(FIRST_OPENED..).count()
    }

    #[must_use]
    pub fn lowest_free(&self) -> u32 {
        let mut candidate = FIRST_OPENED;
        for (number, _) in self.table.range(FIRST_OPENED..) {
            if *number != candidate {
                break;
            }
            candidate = candidate.saturating_add(1);
        }
        candidate
    }

    pub fn close(&mut self, descriptor: u32) {
        self.table.remove(&descriptor);
    }

    pub fn set_position(&mut self, descriptor: u32, position: u64) {
        if let Some(Descriptor::File(file)) = self.table.get_mut(&descriptor) {
            file.position = position;
        }
    }
}
