use std::rc::Rc;

use host_browser::{BrowserPlatform, executor};
use host_core::Runtime;

use crate::abi::with_machine;
use crate::machine::Machine;

pub fn wait_then(platform: &Rc<BrowserPlatform>, milliseconds: u64, wake: fn(&mut Machine)) {
    let elapsed = platform.sleep(milliseconds);
    executor().spawn(async move {
        elapsed.await;
        with_machine(wake);
    });
}
