#![cfg(target_arch = "wasm32")]

pub mod abi;
mod body;
mod callback;
mod console;
mod console_reader;
mod control;
mod endpoint;
mod frames;
mod guest;
mod jit;
pub mod js;
mod memory;
mod network;
mod panic;
mod platform;
mod reactor;
mod ring;
mod stacks;
mod wasi;

pub use callback::{Answer, Notify, NotifyPair, answer_to, notify_to, pair_to};
pub use console::BrowserRing;
pub use console_reader::BrowserConsoleReader;
pub use control::{BrowserControl, BrowserFrames};
pub use endpoint::{Endpoint, EndpointFailure, FailureHandler, WireHandler};
pub use frames::SharedFrames;
pub use guest::{BrowserHost, GuestLink, Raise};
pub use host_core::Handle;
pub use jit::BrowserJit;
pub use memory::PlatformMemory;
pub use network::{BrowserNet, SocketEvent, SocketSink};
pub use panic::report_panics;
pub use platform::BrowserPlatform;
pub use reactor::{Event, answer, attach, executor, on, once, prevent_default, request, subscribe};
pub use ring::SharedRing;
pub use stacks::{
    StackEvent, describe_error, drop_task, error_reason, suspend_forever, suspend_with, switch_to_suspending,
    yield_suspending,
};
pub use wasi::{GuestClock, WasiPlatform, WasiSinks};
