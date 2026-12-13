#![allow(unsafe_code)]

use host_browser::{attach, report_panics};

use crate::harness;

#[unsafe(no_mangle)]
pub extern "C" fn host_attach() {
    attach();
    report_panics();
}

#[unsafe(no_mangle)]
pub extern "C" fn host_start() {
    harness::start();
}
