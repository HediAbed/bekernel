pub mod chunk;
pub mod control;
pub mod integer;
pub mod memory;
pub mod plan;
pub mod registers;
pub mod system;
pub mod vector;

use crate::caps::Caps;
use crate::program::Program;
use crate::rng::Rng;

#[must_use]
pub fn program(seed: u64, caps: Caps) -> Program {
    let mut rng = Rng::new(seed);
    let hostile = plan::is_hostile(&mut rng);
    let space = plan::address_space(&mut rng, hostile);
    let registers = registers::initial(&mut rng, hostile);
    let chunks = control::chunks(&mut rng, caps.table);
    let code = chunk::resolve(&chunks);
    let data_seed = rng.next_u64();
    let plan = plan::of(&mut rng, caps);
    Program { seed, code, registers, space, data_seed, plan, hostile }
}
