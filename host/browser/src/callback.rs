use std::rc::Rc;

use crate::abi;
use host_core::Handle;

pub type Notify = Rc<dyn Fn(u32)>;
pub type NotifyPair = Rc<dyn Fn(u32, u32)>;
pub type Answer = Rc<dyn Fn(u32, &str)>;

#[must_use]
pub fn notify_to(callback: Handle) -> Notify {
    Rc::new(move |argument| abi::invoke(callback, argument))
}

#[must_use]
pub fn pair_to(callback: Handle) -> NotifyPair {
    Rc::new(move |first, second| abi::invoke_pair(callback, first, second))
}

#[must_use]
pub fn answer_to(callback: Handle) -> Answer {
    Rc::new(move |status, text| abi::invoke_with_text(callback, status, text))
}
