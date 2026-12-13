use crate::ImageError;
use crate::leb::ByteReader;

const TRUNCATED_BODY: &str = "kernel remap: truncated function body";
const EMPTY_BLOCK_TYPE: u8 = 0x40;
const VALUE_TYPE_FIRST: u8 = 0x6f;
const VALUE_TYPE_LAST: u8 = 0x7f;
const MULTI_MEMORY_FLAG: u64 = 0x40;
const F32_BYTES: usize = 4;
const F64_BYTES: usize = 8;
const LOCAL_TYPE_BYTES: usize = 1;
const REF_TYPE_BYTES: usize = 1;
const FENCE_RESERVED_BYTES: usize = 1;
const LAST_PLAIN_BULK: u64 = 7;
const BULK_ONE_IMMEDIATE: [u64; 6] = [9, 11, 13, 15, 16, 17];
const BULK_TWO_IMMEDIATES: [u64; 4] = [8, 10, 12, 14];
const ATOMIC_FENCE: u64 = 3;
const MAX_NUMBER_SLEB_BYTES: usize = 7;

const OP_UNREACHABLE: u8 = 0x00;
const OP_NOP: u8 = 0x01;
const OP_BLOCK: u8 = 0x02;
const OP_LOOP: u8 = 0x03;
const OP_IF: u8 = 0x04;
const OP_ELSE: u8 = 0x05;
const OP_END: u8 = 0x0b;
const OP_BR: u8 = 0x0c;
const OP_BR_IF: u8 = 0x0d;
const OP_BR_TABLE: u8 = 0x0e;
const OP_RETURN: u8 = 0x0f;
const OP_CALL: u8 = 0x10;
const OP_CALL_INDIRECT: u8 = 0x11;
const OP_RETURN_CALL: u8 = 0x12;
const OP_RETURN_CALL_INDIRECT: u8 = 0x13;
const OP_DROP: u8 = 0x1a;
const OP_SELECT: u8 = 0x1b;
const OP_SELECT_TYPED: u8 = 0x1c;
const OP_LOCAL_GET: u8 = 0x20;
const OP_LOCAL_SET: u8 = 0x21;
const OP_LOCAL_TEE: u8 = 0x22;
const OP_GLOBAL_GET: u8 = 0x23;
const OP_GLOBAL_SET: u8 = 0x24;
const OP_TABLE_GET: u8 = 0x25;
const OP_TABLE_SET: u8 = 0x26;
const OP_FIRST_MEMORY_ACCESS: u8 = 0x28;
const OP_LAST_MEMORY_ACCESS: u8 = 0x3e;
const OP_MEMORY_SIZE: u8 = 0x3f;
const OP_MEMORY_GROW: u8 = 0x40;
const OP_I32_CONST: u8 = 0x41;
const OP_I64_CONST: u8 = 0x42;
const OP_F32_CONST: u8 = 0x43;
const OP_F64_CONST: u8 = 0x44;
const OP_FIRST_NUMERIC: u8 = 0x45;
const OP_LAST_NUMERIC: u8 = 0xc4;
const OP_REF_NULL: u8 = 0xd0;
const OP_REF_IS_NULL: u8 = 0xd1;
const OP_REF_FUNC: u8 = 0xd2;
const OP_BULK_PREFIX: u8 = 0xfc;
const OP_ATOMIC_PREFIX: u8 = 0xfe;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImmediateKind {
    Func,
    Global,
    Type,
    BlockType,
    Const32,
    Const64,
    Offset,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Immediate {
    pub kind: ImmediateKind,
    pub value: i64,
    pub start: usize,
    pub end: usize,
    pub is_big_number: bool,
}

fn format_error(message: String) -> ImageError {
    ImageError::Format(message)
}

fn has_no_immediates(op: u8) -> bool {
    let plain = matches!(op, OP_UNREACHABLE | OP_NOP | OP_ELSE | OP_END | OP_RETURN);
    let stack = matches!(op, OP_DROP | OP_SELECT | OP_REF_IS_NULL);
    plain || stack || (OP_FIRST_NUMERIC..=OP_LAST_NUMERIC).contains(&op)
}

fn constant_bytes(op: u8) -> usize {
    match op {
        OP_F32_CONST => F32_BYTES,
        OP_F64_CONST => F64_BYTES,
        _ => REF_TYPE_BYTES,
    }
}

struct BodyWalker<'a, 'v> {
    reader: ByteReader<'a>,
    visit: &'v mut dyn FnMut(&Immediate) -> Result<(), ImageError>,
}

impl BodyWalker<'_, '_> {
    fn walk(&mut self, end: usize) -> Result<(), ImageError> {
        let local_groups = self.reader.uleb()?;
        for _ in 0..local_groups {
            self.reader.uleb()?;
            self.reader.skip(LOCAL_TYPE_BYTES);
        }
        while self.reader.position() < end {
            let op = self.reader.u8()?;
            self.instruction(op)?;
        }
        Ok(())
    }

    fn emit(
        &mut self,
        kind: ImmediateKind,
        start: usize,
        value: i64,
        is_big_number: bool,
    ) -> Result<(), ImageError> {
        let immediate = Immediate { kind, value, start, end: self.reader.position(), is_big_number };
        (self.visit)(&immediate)
    }

    fn unsigned_immediate(&mut self, kind: ImmediateKind) -> Result<(), ImageError> {
        let start = self.reader.position();
        let value =
            i64::try_from(self.reader.uleb()?).map_err(|_| format_error(TRUNCATED_BODY.to_owned()))?;
        self.emit(kind, start, value, false)
    }

    fn signed_immediate(&mut self, kind: ImmediateKind) -> Result<(), ImageError> {
        let start = self.reader.position();
        let value = self.reader.sleb()?;
        let is_big_number = self.reader.position() - start > MAX_NUMBER_SLEB_BYTES;
        self.emit(kind, start, value, is_big_number)
    }

    fn memory_argument(&mut self) -> Result<(), ImageError> {
        let alignment = self.reader.uleb()?;
        if alignment & MULTI_MEMORY_FLAG != 0 {
            self.reader.uleb()?;
        }
        self.unsigned_immediate(ImmediateKind::Offset)
    }

    fn block_type(&mut self) -> Result<(), ImageError> {
        let first = self.reader.peek();
        let is_value_type = first.is_some_and(|byte| (VALUE_TYPE_FIRST..=VALUE_TYPE_LAST).contains(&byte));
        if first == Some(EMPTY_BLOCK_TYPE) || is_value_type {
            self.reader.skip(1);
            return Ok(());
        }
        self.signed_immediate_as_number(ImmediateKind::BlockType)
    }

    fn signed_immediate_as_number(&mut self, kind: ImmediateKind) -> Result<(), ImageError> {
        let start = self.reader.position();
        let value = self.reader.sleb()?;
        self.emit(kind, start, value, false)
    }

    fn bulk(&mut self) -> Result<(), ImageError> {
        let sub = self.reader.uleb()?;
        if sub <= LAST_PLAIN_BULK {
            return Ok(());
        }
        if BULK_ONE_IMMEDIATE.contains(&sub) {
            self.reader.uleb()?;
        } else if BULK_TWO_IMMEDIATES.contains(&sub) {
            self.reader.uleb()?;
            self.reader.uleb()?;
        } else {
            return Err(format_error(format!("kernel remap: unknown bulk opcode {sub}")));
        }
        Ok(())
    }

    fn atomic(&mut self) -> Result<(), ImageError> {
        if self.reader.uleb()? == ATOMIC_FENCE {
            self.reader.skip(FENCE_RESERVED_BYTES);
            return Ok(());
        }
        self.memory_argument()
    }

    fn branch_table(&mut self) -> Result<(), ImageError> {
        let targets = self.reader.uleb()?;
        for _ in 0..=targets {
            self.reader.uleb()?;
        }
        Ok(())
    }

    fn instruction(&mut self, op: u8) -> Result<(), ImageError> {
        if has_no_immediates(op) {
            return Ok(());
        }
        match op {
            OP_BLOCK | OP_LOOP | OP_IF => self.block_type(),
            OP_BR | OP_BR_IF | OP_LOCAL_GET | OP_LOCAL_SET | OP_LOCAL_TEE | OP_TABLE_GET | OP_TABLE_SET
            | OP_MEMORY_SIZE | OP_MEMORY_GROW => self.reader.uleb().map(drop),
            OP_BR_TABLE => self.branch_table(),
            OP_CALL | OP_RETURN_CALL | OP_REF_FUNC => self.unsigned_immediate(ImmediateKind::Func),
            OP_CALL_INDIRECT | OP_RETURN_CALL_INDIRECT => {
                self.unsigned_immediate(ImmediateKind::Type)?;
                self.reader.uleb().map(drop)
            }
            OP_SELECT_TYPED => {
                let count = self.reader.uleb_usize()?;
                self.reader.skip(count);
                Ok(())
            }
            OP_GLOBAL_GET | OP_GLOBAL_SET => self.unsigned_immediate(ImmediateKind::Global),
            OP_I32_CONST => self.signed_immediate(ImmediateKind::Const32),
            OP_I64_CONST => self.signed_immediate(ImmediateKind::Const64),
            OP_F32_CONST | OP_F64_CONST | OP_REF_NULL => {
                self.reader.skip(constant_bytes(op));
                Ok(())
            }
            OP_BULK_PREFIX => self.bulk(),
            OP_ATOMIC_PREFIX => self.atomic(),
            OP_FIRST_MEMORY_ACCESS..=OP_LAST_MEMORY_ACCESS => self.memory_argument(),
            _ => Err(format_error(format!(
                "kernel remap: unknown opcode 0x{op:x} at {}",
                self.reader.position() - 1
            ))),
        }
    }
}

pub fn walk_body(
    wasm: &[u8],
    start: usize,
    end: usize,
    visit: &mut dyn FnMut(&Immediate) -> Result<(), ImageError>,
) -> Result<(), ImageError> {
    BodyWalker { reader: ByteReader::new(wasm, TRUNCATED_BODY, start), visit }.walk(end)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn immediates(body: &[u8]) -> Vec<(ImmediateKind, i64, usize, usize, bool)> {
        let mut found = Vec::new();
        walk_body(body, 0, body.len(), &mut |immediate| {
            found.push((
                immediate.kind,
                immediate.value,
                immediate.start,
                immediate.end,
                immediate.is_big_number,
            ));
            Ok(())
        })
        .unwrap();
        found
    }

    #[test]
    fn reports_calls_globals_constants_and_memory_offsets_with_their_byte_extents() {
        let body = [
            0, 0x10, 5, 0x23, 7, 0x41, 0x7f, 0x28, 2, 0x90, 0x01, 0x42, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80,
            0x80, 0x80, 0x01, 0x0b,
        ];
        assert_eq!(
            immediates(&body),
            [
                (ImmediateKind::Func, 5, 2, 3, false),
                (ImmediateKind::Global, 7, 4, 5, false),
                (ImmediateKind::Const32, -1, 6, 7, false),
                (ImmediateKind::Offset, 144, 9, 11, false),
                (ImmediateKind::Const64, 72_057_594_037_927_936, 12, 21, true),
            ]
        );
    }

    #[test]
    fn block_types_are_reported_only_when_they_name_a_function_type() {
        let body = [0, 0x02, 0x40, 0x02, 0x7f, 0x02, 0x03, 0x0b, 0x0b, 0x0b];
        assert_eq!(immediates(&body), [(ImmediateKind::BlockType, 3, 6, 7, false)]);
    }

    #[test]
    fn refuses_an_opcode_it_does_not_know() {
        let error = walk_body(&[0, 0xfd], 0, 2, &mut |_| Ok(())).unwrap_err();
        assert!(error.to_string().contains("unknown opcode 0xfd at 1"), "{error}");
    }
}
