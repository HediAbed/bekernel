#![no_std]

#[cfg(test)]
extern crate std;

pub mod cases;
mod context;
mod dispatch;
mod error;
pub mod families;
mod memory;
mod route;
pub mod shared;
#[cfg(any(test, feature = "testing"))]
pub mod testing;

pub use context::Context;
pub use dispatch::{Completion, Outcome, exec, exec_group};
pub use error::{ExecError, MemoryFault};
pub use memory::{AtomicOperation, Memory, Size};
pub use route::{Group, route};
