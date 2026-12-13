use crate::support::machine::{DESKTOP_DISPLAY, DesktopOptions, boot_desktop};
use crate::support::session::{wait_for_ready_session, wait_for_welcome};
use crate::support::suite::run_suite;

const LOW_MEMORY_MIB: u32 = 2048;

#[test]
#[ignore = "boots the desktop image, cargo xtask desktop-tests runs it"]
fn run() -> Result<(), String> {
    run_suite("memory", |steps| {
        let guest = boot_desktop(
            &steps.stops(),
            DESKTOP_DISPLAY,
            DesktopOptions { memory_mib: Some(LOW_MEMORY_MIB) },
            None,
        )?;
        steps.step("starts the desktop and shows the welcome file", || {
            wait_for_ready_session(&guest)?;
            wait_for_welcome(&guest)
        });
        Ok(())
    })
}
