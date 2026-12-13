use std::time::Duration;

use vm_host::Guest;

use super::failure::{Outcome, ensure, ensure_eq};
use super::interaction::{has_window, launch, time_until_window};
use super::session::{is_running, run_as_user_checked, window_list};
use super::waiting::wait_for;

const APP_TIMEOUT: Duration = Duration::from_secs(300);
const QUICK_APP_TIMEOUT: Duration = Duration::from_secs(60);
const LINK_PAGE_DIRECTORY: &str = "/tmp/link-pages";
const LINK_SERVER_ADDRESS: &str = "127.0.0.1";
const LINK_SERVER_PORT: u16 = 8099;
const LINK_SERVER_SETTLE_S: u32 = 1;
const SINGLE_WINDOW: usize = 1;
const USER_APPLICATIONS: &str = "$HOME/.local/share/applications";
const ACTIVE: &str = "state:active";

#[derive(Debug, Clone, Copy)]
pub struct App {
    pub name: &'static str,
    pub id: &'static str,
    pub process: &'static str,
    pub launcher: &'static str,
    pub target: &'static str,
    pub title: &'static str,
}

pub const BROWSER: App = App {
    name: "Chromium",
    id: "chromium",
    process: "chromium",
    launcher: "chromium.desktop",
    target: "https://example.com/",
    title: "Example Domain",
};

pub const EDITOR: App = App {
    name: "VSCodium",
    id: "com.visualstudio.CodeOSS",
    process: "codium",
    launcher: "com.visualstudio.CodeOSS.desktop",
    target: "/etc/hostname",
    title: "hostname - VSCodium",
};

const EDITOR_TYPED_TARGET: &str = "/etc/hosts";
const EDITOR_TYPED_TITLE: &str = "hosts - VSCodium";

#[derive(Debug, Clone, Copy)]
struct LinkOpener {
    name: &'static str,
    command: &'static str,
    page: &'static str,
    title: &'static str,
}

const LINK_OPENERS: [LinkOpener; 2] = [
    LinkOpener {
        name: "xdg-open",
        command: "xdg-open",
        page: "opened-by-xdg-open",
        title: "Opened by xdg-open",
    },
    LinkOpener {
        name: "gio open",
        command: "gio open",
        page: "opened-by-gio-open",
        title: "Opened by gio open",
    },
];

fn launcher_path(app: App) -> String {
    format!("{USER_APPLICATIONS}/{}", app.launcher)
}

fn open_from_launcher(guest: &Guest, app: App) -> Outcome<Duration> {
    launch(guest, &format!("gio launch {} {}", launcher_path(app), app.target), app.id)?;
    time_until_window(APP_TIMEOUT, &format!("{} showing {}", app.name, app.target), || {
        Ok(window_list(guest)?.contains(app.title))
    })
}

fn close_app(guest: &Guest, app: App) -> Outcome {
    run_as_user_checked(guest, &format!("wlrctl toplevel close app_id:{}", app.id))?;
    wait_for(&format!("{} gone", app.name), APP_TIMEOUT, || {
        Ok((!is_running(guest, app.process)?).then_some(()))
    })
}

fn windows_of(guest: &Guest, app: App) -> Outcome<usize> {
    let prefix = format!("{}: ", app.id);
    Ok(window_list(guest)?.lines().filter(|line| line.starts_with(&prefix)).count())
}

fn assert_launcher_focuses_running_app(guest: &Guest, app: App) -> Outcome {
    launch(guest, &format!("gio launch {}", launcher_path(app)), &format!("{}-again", app.id))?;
    let app_id = format!("app_id:{}", app.id);
    wait_for(&format!("{} in front", app.name), QUICK_APP_TIMEOUT, || {
        Ok(has_window(guest, &[&app_id, ACTIVE])?.then_some(()))
    })?;
    ensure_eq(&windows_of(guest, app)?, &SINGLE_WINDOW, || {
        format!("{} opened another window instead of showing the running one", app.name)
    })
}

fn serve_link_pages(guest: &Guest) -> Outcome {
    let pages: Vec<String> = LINK_OPENERS
        .iter()
        .map(|opener| {
            format!("printf '<title>{}</title>' >{LINK_PAGE_DIRECTORY}/{}.html", opener.title, opener.page)
        })
        .collect();
    run_as_user_checked(guest, &format!("mkdir -p {LINK_PAGE_DIRECTORY} && {}", pages.join(" && ")))?;
    launch(
        guest,
        &format!(
            "python3 -m http.server {LINK_SERVER_PORT} --bind {LINK_SERVER_ADDRESS} --directory {LINK_PAGE_DIRECTORY}"
        ),
        "link-pages",
    )?;
    run_as_user_checked(guest, &format!("sleep {LINK_SERVER_SETTLE_S}"))?;
    Ok(())
}

pub fn assert_links_open_in_running_browser(guest: &Guest, app: App) -> Outcome {
    serve_link_pages(guest)?;
    for opener in LINK_OPENERS {
        let link = format!("http://{LINK_SERVER_ADDRESS}:{LINK_SERVER_PORT}/{}.html", opener.page);
        launch(guest, &format!("{} {link}", opener.command), opener.page)?;
        wait_for(&format!("{} link shown by {}", opener.name, app.name), QUICK_APP_TIMEOUT, || {
            Ok(window_list(guest)?.contains(opener.title).then_some(()))
        })?;
        ensure_eq(&windows_of(guest, app)?, &SINGLE_WINDOW, || {
            format!("{} opened another {} window instead of using the running one", opener.name, app.name)
        })?;
    }
    Ok(())
}

pub fn assert_typed_command_opens_file_in_running_editor(guest: &Guest, app: App) -> Outcome {
    launch(guest, &format!("codium {EDITOR_TYPED_TARGET}"), &format!("{}-typed", app.process))?;
    wait_for(&format!("{} showing {EDITOR_TYPED_TARGET}", app.name), APP_TIMEOUT, || {
        Ok(window_list(guest)?.contains(EDITOR_TYPED_TITLE).then_some(()))
    })?;
    ensure_eq(&windows_of(guest, app)?, &SINGLE_WINDOW, || {
        format!("the typed command opened another {} window instead of using the running one", app.name)
    })?;
    let version = run_as_user_checked(guest, "codium --version")?;
    ensure(version.lines().any(is_version), || {
        "the codium command no longer reaches the real command line tool".to_owned()
    })
}

fn is_version(line: &str) -> bool {
    let parts: Vec<&str> = line.split('.').collect();
    parts.len() == 3
        && parts.iter().all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
}

pub fn first_and_second_start(guest: &Guest, app: App, report: &dyn Fn(&str)) -> Outcome {
    report(&format!("{} first start: {} ms", app.name, open_from_launcher(guest, app)?.as_millis()));
    close_app(guest, app)?;
    report(&format!("{} second start: {} ms", app.name, open_from_launcher(guest, app)?.as_millis()));
    assert_launcher_focuses_running_app(guest, app)
}
