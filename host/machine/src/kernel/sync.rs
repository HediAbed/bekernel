use std::cell::Cell;
use std::rc::Rc;

use host_browser::{Answer, executor};
use host_core::{IRQ_SYNC, Runtime};

use super::with_kernel;
use crate::abi::with_machine;
use crate::shared::platform;

const SAVED: u32 = 0;
const TIMED_OUT: u32 = 1;
const NO_TEXT: &str = "";

pub fn request_sync(timeout_ms: u64, done: Answer) {
    let platform = platform();
    if with_machine(|machine| machine.persistent_disks()) == 0 {
        done(SAVED, NO_TEXT);
        return;
    }
    if !with_kernel(|kernel| kernel.has_irq_word() && !kernel.is_over()) {
        with_machine(|machine| machine.disks_settled(done));
        return;
    }
    let saved = with_machine(|machine| machine.sync_flushed());
    with_kernel(|kernel| kernel.raise_bits(1 << IRQ_SYNC));
    let answered = Rc::new(Cell::new(false));
    let elapsed = platform.sleep(timeout_ms);
    let (flag, reply) = (Rc::clone(&answered), Rc::clone(&done));
    executor().spawn(async move {
        saved.await;
        if !flag.replace(true) {
            reply(SAVED, NO_TEXT);
        }
    });
    executor().spawn(async move {
        elapsed.await;
        if !answered.replace(true) {
            with_kernel(|kernel| {
                if !kernel.is_over() {
                    kernel.clear_irq_bits(1 << IRQ_SYNC);
                }
            });
            done(TIMED_OUT, NO_TEXT);
        }
    });
    executor().run();
}
