#![allow(unsafe_code)]

#[cfg(feature = "entry")]
use host_browser::js::OWN_MEMORY;
#[cfg(feature = "entry")]
use host_browser::{attach, report_panics};

#[cfg(feature = "entry")]
use crate::desktop;
#[cfg(feature = "entry")]
use crate::platform::platform;

#[cfg(feature = "entry")]
#[unsafe(no_mangle)]
pub extern "C" fn host_attach() {
    attach();
    report_panics();
    platform().attach_own(OWN_MEMORY);
}

#[cfg(feature = "entry")]
#[unsafe(no_mangle)]
pub extern "C" fn host_start() {
    desktop::start();
}
