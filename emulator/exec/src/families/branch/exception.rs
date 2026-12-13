use kwemu_state::Exit;

use crate::context::Context;
use crate::memory::Memory;

const SELECT_MASK: u32 = 0x00e0_001f;
const SUPERVISOR_CALL: u32 = 0x0000_0001;
const BREAKPOINT: u32 = 0x0020_0000;

pub fn exec<M: Memory>(cx: &mut Context<'_, M>, word: u32) -> Exit {
    match word & SELECT_MASK {
        SUPERVISOR_CALL => cx.syscall(),
        BREAKPOINT => cx.breakpoint(word),
        _ => cx.illegal(word),
    }
}
