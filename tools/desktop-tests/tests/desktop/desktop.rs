use std::time::Duration;

use vm_host::{DisplayMode, DisplaySize, ExitKind, Guest, MAX_CLIPBOARD_TEXT_BYTES};

use crate::support::clipboard::{
    copy_bytes_in_guest, copy_in_guest, filled_text, guest_clipboard, record_texts, recorded, send_to_guest,
    stay_quiet, wait_for_clipboard_channel, wait_for_guest_clipboard, wait_for_large_text, wait_for_text,
};
use crate::support::failure::{Failure, Outcome, ensure, ensure_eq};
use crate::support::interaction::{has_window, launch, run_in_session, time_until_window};
use crate::support::launchers::{
    FILE_MANAGER_LAUNCHER, TERMINAL_LAUNCHER, assert_each_click_opens_another_window,
};
use crate::support::machine::{DESKTOP_DISPLAY, DesktopOptions, boot_desktop};
use crate::support::screenshot::{capture, capture_if_shown};
use crate::support::session::{
    SESSION_TIMEOUT, run_as_user, run_as_user_checked, wait_for_ready_session, wait_for_welcome, window_list,
};
use crate::support::suite::run_suite;
use crate::support::waiting::wait_for;

const RESIZED: DisplaySize = DisplaySize { width: 1024, height: 768 };
const RESIZE_TIMEOUT: Duration = Duration::from_secs(60);
const NETWORK_TIMEOUT: Duration = Duration::from_secs(60);
const QUICK_APP_TIMEOUT: Duration = Duration::from_secs(60);
const POWER_OFF_TIMEOUT: Duration = Duration::from_secs(120);
const MIN_DESKTOP_COLORS: usize = 64;
const HTTP_OK: &str = "200";
const HTTPS_PROBE_URL: &str = "https://deb.debian.org/debian/";
const HTTPS_PROBE_MAX_S: u32 = 20;
const POWER_OFF_EXIT_CODE: i32 = 0;
const TERMINAL_APP_ID: &str = "xfce4-terminal";
const FILE_MANAGER_APP_ID: &str = "Thunar";
const FILE_MANAGER_COMMAND: &str = "thunar \"$HOME\"";
const PANEL_PLUGINS_QUERY: &str = "xfconf-query -c xfce4-panel -p /plugins -lv";
const LABWC_CONFIG: &str = "$HOME/.config/xfce4/labwc/rc.xml";
const ONE_DESKTOP: &str = "<desktops number=\"1\"/>";
const TEXT_FROM_HOST: &str = "text from the host: héllo, 日本語";
const TEXT_FROM_DESKTOP: &str = "text from the desktop: grüße, Ελληνικά";
const SECOND_TEXT_FROM_HOST: &str = "second text from the host";
const TEXT_AFTER_REFUSAL: &str = "small text after a refused one";
const ECHO_QUIET: Duration = Duration::from_secs(5);
const TRUE_COLOUR_ESCAPE: &str = "38;2;";
const LOGIN_PROMPT_EXPANSION: &str = "bash -lic 'printf %s \"${PS1@P}\"' 2>/dev/null";
const PROMPT_EXPANSION: &str = "bash -ic 'printf %s \"${PS1@P}\"' 2>/dev/null";
const SESSION_USER: &str = "user";
const HOST_NAME: &str = "bekernel";
const BELL: char = '\x07';
const OSC_START_BYTES: usize = 2;
const CSI_START_BYTES: usize = 2;
const START_OF_HEADING: char = '\x01';
const START_OF_TEXT: char = '\x02';

fn time_to_app(guest: &Guest, command: &str, app_id: &str, report: &dyn Fn(&str)) -> Outcome {
    launch(guest, command, app_id)?;
    let criterion = format!("app_id:{app_id}");
    let elapsed = time_until_window(QUICK_APP_TIMEOUT, &format!("{app_id} window"), || {
        has_window(guest, &[&criterion])
    })?;
    report(&format!("{app_id} start: {} ms", elapsed.as_millis()));
    Ok(())
}

fn decoration_length(text: &str) -> usize {
    if let Some(after) = text.strip_prefix("\x1b]") {
        return after.find(BELL).map_or(0, |at| OSC_START_BYTES + at + BELL.len_utf8());
    }
    if let Some(after) = text.strip_prefix("\x1b[") {
        let parameters = after.bytes().take_while(|byte| byte.is_ascii_digit() || *byte == b';').count();
        let ended = after.as_bytes().get(parameters) == Some(&b'm');
        return if ended { CSI_START_BYTES + parameters + 1 } else { 0 };
    }
    usize::from(text.starts_with([START_OF_HEADING, START_OF_TEXT]))
}

fn strip_prompt_decorations(text: &str) -> String {
    let mut shown = String::new();
    let mut rest = text;
    while let Some(character) = rest.chars().next() {
        let skipped = decoration_length(rest);
        if skipped > 0 {
            rest = &rest[skipped..];
        } else {
            shown.push(character);
            rest = &rest[character.len_utf8()..];
        }
    }
    shown
}

fn starts_the_session_on_the_display(guest: &Guest) -> Outcome {
    wait_for_ready_session(guest)?;
    wait_for("desktop picture", SESSION_TIMEOUT, || {
        let picture = capture_if_shown(guest, "desktop")?;
        Ok(picture.filter(|picture| picture.distinct_colors >= MIN_DESKTOP_COLORS))
    })?;
    let mode = guest.display_mode()?;
    ensure_eq(
        &mode,
        &Some(DisplayMode { width: DESKTOP_DISPLAY.width, height: DESKTOP_DISPLAY.height }),
        || "the display mode".to_owned(),
    )
}

fn has_one_workspace_and_no_switcher(guest: &Guest) -> Outcome {
    let plugins = run_in_session(guest, PANEL_PLUGINS_QUERY)?;
    ensure(!plugins.contains("pager"), || format!("the panel still has a pager:\n{plugins}"))?;
    let config = run_as_user_checked(guest, &format!("cat {LABWC_CONFIG}"))?;
    ensure(config.contains(ONE_DESKTOP), || "the window manager is not set to one desktop".to_owned())?;
    ensure(!config.contains("GoToDesktop"), || "a key still goes to another desktop".to_owned())?;
    ensure(!window_list(guest)?.contains("Workspace"), || {
        "a workspace is named in the window list".to_owned()
    })
}

fn follows_a_display_size_change(guest: &Guest) -> Outcome {
    guest.update_display_size(RESIZED)?;
    wait_for("resized mode", RESIZE_TIMEOUT, || {
        let mode = guest.display_mode()?;
        Ok(mode.filter(|mode| mode.width == RESIZED.width && mode.height == RESIZED.height))
    })?;
    let picture = capture(guest, "desktop-resized")?;
    ensure_eq(&(picture.width, picture.height), &(RESIZED.width, RESIZED.height), || {
        "the picture size".to_owned()
    })
}

fn gives_shells_the_debian_prompt(guest: &Guest) -> Outcome {
    let source = run_as_user_checked(guest, "bash -ic 'printf %s \"$PS1\"' 2>/dev/null")?;
    ensure(!source.contains(TRUE_COLOUR_ESCAPE), || format!("unexpected prompt: {source}"))?;
    for expansion in [PROMPT_EXPANSION, LOGIN_PROMPT_EXPANSION] {
        let shown = strip_prompt_decorations(&run_as_user_checked(guest, expansion)?);
        ensure(shown.starts_with(&format!("{SESSION_USER}@{HOST_NAME}:")), || {
            format!("{expansion} shows {shown:?}")
        })?;
    }
    Ok(())
}

fn reaches_the_internet_over_https(guest: &Guest) -> Outcome {
    let status = wait_for("HTTPS response", NETWORK_TIMEOUT, || {
        let probe = run_as_user(
            guest,
            &format!(
                "curl -sS --max-time {HTTPS_PROBE_MAX_S} -o /dev/null -w '%{{http_code}}' {HTTPS_PROBE_URL}"
            ),
        )?;
        Ok((probe.stdout == HTTP_OK).then_some(probe.stdout))
    })?;
    ensure_eq(&status, &HTTP_OK.to_owned(), || "the HTTPS status".to_owned())
}

fn texts_from_the_desktop_reach_the_host(guest: &Guest) -> Outcome {
    let texts = record_texts(guest);
    copy_in_guest(guest, TEXT_FROM_DESKTOP)?;
    wait_for_text(&texts, TEXT_FROM_DESKTOP)
}

fn text_is_not_sent_back_to_where_it_came_from(guest: &Guest) -> Outcome {
    let texts = record_texts(guest);
    send_to_guest(guest, TEXT_FROM_HOST)?;
    send_to_guest(guest, SECOND_TEXT_FROM_HOST)?;
    wait_for_guest_clipboard(guest, SECOND_TEXT_FROM_HOST)?;
    stay_quiet(ECHO_QUIET);
    ensure(recorded(&texts).is_empty(), || "the desktop sent the host's own text back".to_owned())
}

fn refuses_text_above_the_limit_and_passes_text_at_it(guest: &Guest) -> Outcome {
    let texts = record_texts(guest);
    send_to_guest(guest, TEXT_FROM_HOST)?;
    wait_for_guest_clipboard(guest, TEXT_FROM_HOST)?;
    let refused = guest.clipboard().send(&filled_text(MAX_CLIPBOARD_TEXT_BYTES + 1));
    ensure(matches!(refused, Err(vm_host::ClipboardError::TooLarge { .. })), || {
        "a text above the limit was not refused".to_owned()
    })?;
    ensure_eq(&guest_clipboard(guest)?, &TEXT_FROM_HOST.to_owned(), || {
        "a refused text changed the desktop clipboard".to_owned()
    })?;
    copy_bytes_in_guest(guest, MAX_CLIPBOARD_TEXT_BYTES + 1)?;
    copy_in_guest(guest, TEXT_AFTER_REFUSAL)?;
    wait_for_text(&texts, TEXT_AFTER_REFUSAL)?;
    ensure(recorded(&texts).iter().all(|text| text.len() <= MAX_CLIPBOARD_TEXT_BYTES), || {
        "a text above the limit reached the host".to_owned()
    })?;
    copy_bytes_in_guest(guest, MAX_CLIPBOARD_TEXT_BYTES)?;
    wait_for_large_text(&texts, &filled_text(MAX_CLIPBOARD_TEXT_BYTES))
}

fn powers_off_from_the_session(guest: &Guest) -> Outcome {
    run_in_session(guest, "setsid -f xfce4-session-logout --halt </dev/null >/dev/null 2>&1")?;
    let Some(report) = guest.wait_exit(POWER_OFF_TIMEOUT) else {
        return Err(Failure(format!("power off: not within {} ms", POWER_OFF_TIMEOUT.as_millis())));
    };
    ensure_eq(&report.kind, &ExitKind::Halt, || "the kind of exit".to_owned())?;
    ensure_eq(&report.code, &POWER_OFF_EXIT_CODE, || "the exit code".to_owned())
}

#[test]
#[ignore = "boots the desktop image, cargo xtask desktop-tests runs it"]
fn run() -> Result<(), String> {
    run_suite("desktop", |steps| {
        let guest = boot_desktop(&steps.stops(), DESKTOP_DISPLAY, DesktopOptions::default(), None)?;
        let report = steps.reporter();
        steps.step("starts the Xfce Wayland session on the virtio-gpu display", || {
            starts_the_session_on_the_display(&guest)
        });
        steps.step("has one workspace and no workspace switcher", || {
            has_one_workspace_and_no_switcher(&guest)
        });
        steps.step("follows a display size change from the host", || follows_a_display_size_change(&guest));
        steps.step("gives interactive shells the Debian prompt", || gives_shells_the_debian_prompt(&guest));
        steps.step("reaches the internet over HTTPS", || reaches_the_internet_over_https(&guest));
        steps.step("shows the welcome file after login", || {
            wait_for_welcome(&guest)?;
            capture(&guest, "welcome")?;
            Ok(())
        });
        steps.step("opens the terminal and the file manager quickly", || {
            time_to_app(&guest, TERMINAL_APP_ID, TERMINAL_APP_ID, &report)?;
            capture(&guest, "terminal")?;
            time_to_app(&guest, FILE_MANAGER_COMMAND, FILE_MANAGER_APP_ID, &report)
        });
        steps.step(
            "opens another terminal and another file manager window on every click of their panel launchers",
            || {
                assert_each_click_opens_another_window(&guest, TERMINAL_LAUNCHER)?;
                assert_each_click_opens_another_window(&guest, FILE_MANAGER_LAUNCHER)
            },
        );
        steps.step("copies text from the host to the desktop", || {
            wait_for_clipboard_channel(&guest)?;
            send_to_guest(&guest, TEXT_FROM_HOST)?;
            wait_for_guest_clipboard(&guest, TEXT_FROM_HOST)
        });
        steps.step("copies text from the desktop to the host", || {
            texts_from_the_desktop_reach_the_host(&guest)
        });
        steps.step("does not send text back to where it came from", || {
            text_is_not_sent_back_to_where_it_came_from(&guest)
        });
        steps.step(
            "refuses text above the size limit in both directions and passes text at the limit",
            || refuses_text_above_the_limit_and_passes_text_at_it(&guest),
        );
        steps.step("powers the machine off from the Xfce session", || powers_off_from_the_session(&guest));
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_decorations_are_removed_and_text_is_kept() {
        let prompt = "\x1b]0;title\x07\x01\x1b[01;32m\x02user@bekernel\x01\x1b[0m\x02:~$ ";
        assert_eq!(strip_prompt_decorations(prompt), "user@bekernel:~$ ");
        assert_eq!(strip_prompt_decorations("a\x1b[3Jb\x1b]x"), "a\x1b[3Jb\x1b]x");
    }
}
