use std::rc::Rc;

use host_browser::BrowserPlatform;

thread_local! {
    static PLATFORM: Rc<BrowserPlatform> = Rc::new(BrowserPlatform::default());
}

pub fn platform() -> Rc<BrowserPlatform> {
    PLATFORM.with(Rc::clone)
}
