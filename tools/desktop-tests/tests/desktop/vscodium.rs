use crate::support::apps::{
    EDITOR, assert_typed_command_opens_file_in_running_editor, first_and_second_start,
};
use crate::support::machine::{DESKTOP_DISPLAY, DesktopOptions, boot_desktop};
use crate::support::screenshot::capture;
use crate::support::session::{wait_for_ready_session, wait_for_welcome};
use crate::support::suite::run_suite;

#[test]
#[ignore = "boots the desktop image, cargo xtask desktop-tests runs it"]
fn run() -> Result<(), String> {
    run_suite("vscodium", |steps| {
        let guest = boot_desktop(&steps.stops(), DESKTOP_DISPLAY, DesktopOptions::default(), None)?;
        let report = steps.reporter();
        steps.step("opens a file in VSCodium from its launcher", || {
            wait_for_ready_session(&guest)?;
            wait_for_welcome(&guest)?;
            first_and_second_start(&guest, EDITOR, &report)?;
            capture(&guest, "vscodium")?;
            Ok(())
        });
        steps.step("opens a file typed after the codium command in the running editor", || {
            assert_typed_command_opens_file_in_running_editor(&guest, EDITOR)
        });
        Ok(())
    })
}
