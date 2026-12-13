use crate::support::failure::{ensure, ensure_eq};
use crate::support::machine::{DESKTOP_DISPLAY, DesktopOptions, ROOT_USER, boot_desktop};
use crate::support::session::{run_as_user_checked, wait_for_ready_session, wait_for_welcome};
use crate::support::sound::{PULSE_TONE, WAVE_FILE, write_wave};
use crate::support::suite::run_suite;
use vm_host::ExecOptions;

const NO_SOUND_CARD_LOG: &str = "kwsnd: no host audio";

#[test]
#[ignore = "boots the desktop image, cargo xtask desktop-tests runs it"]
fn run() -> Result<(), String> {
    run_suite("sound_refused", |steps| {
        let guest = boot_desktop(&steps.stops(), DESKTOP_DISPLAY, DesktopOptions::default(), None)?;
        steps.step("still starts the desktop, without a sound card", || {
            wait_for_ready_session(&guest)?;
            let devices = guest.exec("/bin/ls", &["/dev/snd"], &ExecOptions::as_user(ROOT_USER))?;
            ensure_eq(&(devices.exit_code != Some(0)), &true, || "the guest lists /dev/snd".to_owned())?;
            let log = guest.exec("/bin/dmesg", &[], &ExecOptions::as_user(ROOT_USER))?;
            ensure(log.stdout.contains(NO_SOUND_CARD_LOG), || {
                "the kernel did not say it has no audio".to_owned()
            })?;
            wait_for_welcome(&guest)
        });
        steps.step("lets a program that plays sound finish normally", || {
            write_wave(&guest, WAVE_FILE, PULSE_TONE)?;
            run_as_user_checked(&guest, &format!("paplay {WAVE_FILE}"))?;
            Ok(())
        });
        Ok(())
    })
}
