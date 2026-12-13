use crate::support::apps::{BROWSER, assert_links_open_in_running_browser, first_and_second_start};
use crate::support::chromium_parity::assert_launcher_passes_what_the_debian_wrapper_passes;
use crate::support::machine::{DESKTOP_DISPLAY, DesktopOptions, boot_desktop};
use crate::support::screenshot::capture;
use crate::support::session::{wait_for_ready_session, wait_for_welcome};
use crate::support::suite::run_suite;

#[test]
#[ignore = "boots the desktop image, cargo xtask desktop-tests runs it"]
fn run() -> Result<(), String> {
    run_suite("chromium", |steps| {
        let guest = boot_desktop(&steps.stops(), DESKTOP_DISPLAY, DesktopOptions::default(), None)?;
        let report = steps.reporter();
        steps.step("opens a web page in Chromium from its launcher", || {
            wait_for_ready_session(&guest)?;
            wait_for_welcome(&guest)?;
            first_and_second_start(&guest, BROWSER, &report)?;
            capture(&guest, "browser")?;
            Ok(())
        });
        steps.step("starts Chromium with the arguments and variables of the Debian wrapper", || {
            assert_launcher_passes_what_the_debian_wrapper_passes(&guest, BROWSER)
        });
        steps.step("opens a link from another program in the running Chromium", || {
            assert_links_open_in_running_browser(&guest, BROWSER)
        });
        Ok(())
    })
}
