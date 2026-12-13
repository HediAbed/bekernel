mod atomic;
mod branch;
mod chain;
mod encoding;
mod fake;
mod flags;
mod frozen;
mod generic_fast;
mod kills;
mod members;
mod module;
mod policy;
mod replay;
mod slots;
mod spans;
mod vec;
mod vec_emit;

use kwemu_mmu::types::MODULE_BUFFER_BYTES;

use crate::emit::Emit;

pub fn fresh() -> std::boxed::Box<[u8; MODULE_BUFFER_BYTES]> {
    let Ok(buffer) = std::vec![0_u8; MODULE_BUFFER_BYTES].into_boxed_slice().try_into() else {
        unreachable!()
    };
    buffer
}

pub fn with_emit(mem32: bool, body: impl FnOnce(&mut Emit<'_>)) -> (std::vec::Vec<u8>, bool) {
    let mut buffer = fresh();
    let mut emit = Emit::new(&mut buffer, mem32);
    body(&mut emit);
    let (length, ok) = (emit.pos, emit.ok);
    (buffer[..length].to_vec(), ok)
}
