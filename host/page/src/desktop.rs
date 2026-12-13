use std::cell::RefCell;
use std::rc::Rc;

use host_browser::abi::{self, ConsoleLevel, ElementKind};
use host_browser::{Handle, executor, request};
use host_core::{
    Capabilities, ExitInfo, RING_BYTES, STATS_EVENT, ToWorker, Utf8Stream, describe_progress, exit_message,
    has_parameter, is_restart, support_problems,
};

use crate::boot;
use crate::config::{CONSOLE_PARAMETER, DATA_DISK_LOCK};
use crate::page::Page;
use crate::session::Hooks;
use crate::status::{DISPLAY_ID, PageError, Retry, Status, element};

const START_AGAIN: &str = "Start again";
const UNSUPPORTED: &str = "The desktop cannot start.";
const OTHER_TAB: &str = "The desktop is already open in another tab.";
const CLOSE_OTHER: &str = "Close the other tab, and then start the desktop here.";
const COULD_NOT_START: &str = "The desktop could not start.";
const PREPARING: &str = "Preparing the kernel";
const STARTING_DESKTOP: &str = "Starting the desktop";
const NO_CONTEXT: &str = "the display does not have a 2D context";
const USER_ACTION_EVENTS: [&str; 2] = ["pointerdown", "keydown"];

pub fn start() {
    executor().spawn(main());
    executor().run();
}

fn reload() -> Retry {
    Rc::new(abi::reload)
}

fn log(text: &str) {
    abi::write_console(ConsoleLevel::Info, text);
}

async fn main() {
    let status = match Status::new() {
        Ok(status) => status,
        Err(error) => {
            abi::write_console(ConsoleLevel::Error, &format!("PageError: {error}"));
            return;
        }
    };
    let capabilities =
        Capabilities { jspi: abi::has_jspi(), isolated: abi::is_isolated(), storage: abi::has_storage() };
    let problems = support_problems(capabilities);
    if !problems.is_empty() {
        let lines: Vec<String> = problems.iter().map(host_core::SupportProblem::line).collect();
        status.fail(UNSUPPORTED, &lines, None);
        return;
    }
    let (tag, grant) = request(|event| (!event.failed).then(|| event.keep()));
    abi::acquire_lock(DATA_DISK_LOCK, tag);
    let Some(release) = grant.await else {
        status.fail(OTHER_TAB, &[CLOSE_OTHER.to_owned()], Some((START_AGAIN, reload())));
        return;
    };
    let status = Rc::new(status);
    if let Err(message) = run_desktop(&status).await {
        abi::write_console(ConsoleLevel::Error, &message);
        status.fail(COULD_NOT_START, &[message], Some((START_AGAIN, reload())));
    }
    abi::release_lock(release);
}

fn hooks(page: &Rc<Page>) -> Hooks {
    let (progress, display, input, text) =
        (Rc::clone(page), Rc::clone(page), Rc::clone(page), Rc::clone(page));
    Hooks {
        progress: Box::new(move |value| {
            let step = describe_progress(value, abi::megabytes_text);
            progress.status.step(&step.message, step.fraction);
        }),
        display: Box::new(move |mode| {
            display.set_mode(mode);
            if mode.is_none() {
                display.status.step(STARTING_DESKTOP, None);
            }
        }),
        input: Box::new(move |keyboard, tablet| input.update_input(keyboard, tablet)),
        disk_error: Box::new(|message| {
            abi::write_console(ConsoleLevel::Error, &format!("user disk: {message}"));
        }),
        clipboard_text: Box::new(move |copied| text.to_user(copied)),
        log: Box::new(log),
    }
}

fn register_user_actions(page: &Rc<Page>) {
    for name in USER_ACTION_EVENTS {
        let registered = page.listen(page.canvas, name, 0, |page, _| page.on_user_action());
        page.actions.borrow_mut().push(registered);
    }
}

fn register_lifecycle(page: &Rc<Page>) -> Vec<Handle> {
    let persist = |page: &Rc<Page>, _| {
        if let Some(session) = page.session() {
            session.sync();
        }
    };
    let hidden = |page: &Rc<Page>, _| {
        if crate::events::page_hidden()
            && let Some(session) = page.session()
        {
            session.sync();
        }
    };
    vec![
        page.listen(abi::window(), "pagehide", 0, persist),
        page.listen(abi::document(), "visibilitychange", 0, hidden),
    ]
}

fn listen_for_jit_stats(page: &Rc<Page>) -> Handle {
    page.listen(abi::window(), STATS_EVENT, 0, |page, _| {
        if let Some(session) = page.session() {
            session.post(ToWorker::JitStats);
        }
    })
}

fn mirror_console(page: &Rc<Page>) {
    let Some(session) = page.session() else { return };
    let decoder = RefCell::new(Utf8Stream::default());
    session.on_output(Box::new(move |bytes| {
        let text = decoder.borrow_mut().push(bytes);
        abi::write_console(ConsoleLevel::Debug, &text);
    }));
}

fn describe(failure: &crate::session::BootFailure) -> String {
    failure.message.clone()
}

async fn run_desktop(status: &Rc<Status>) -> Result<(), String> {
    let canvas = element(DISPLAY_ID, ElementKind::Canvas).map_err(|error: PageError| error.to_string())?;
    let context = abi::drawing_context(canvas).ok_or_else(|| NO_CONTEXT.to_owned())?;
    let ring = abi::new_shared_buffer(RING_BYTES);
    let page = Page::new(Rc::clone(status), canvas, context, ring);
    page.install_screen();
    register_user_actions(&page);
    page.start_clipboard();
    page.install_input();
    status.step(PREPARING, None);
    let session = boot::create(&page, hooks(&page)).await.map_err(|failure| describe(&failure))?;
    status.step(STARTING_DESKTOP, None);
    page.attach_screen();
    if has_parameter(&abi::location(), CONSOLE_PARAMETER) {
        mirror_console(&page);
        let listener = listen_for_jit_stats(&page);
        page.actions.borrow_mut().push(listener);
    }
    let lifecycle = register_lifecycle(&page);
    let exit = session.exited().wait().await;
    for registration in lifecycle {
        abi::unlisten(registration);
    }
    finish(&page, &exit);
    Ok(())
}

fn finish(page: &Rc<Page>, exit: &ExitInfo) {
    page.dispose_input();
    page.dispose_clipboard();
    page.dispose_audio();
    for registration in std::mem::take(&mut *page.actions.borrow_mut()) {
        abi::unlisten(registration);
    }
    page.detach_screen();
    *page.session.borrow_mut() = None;
    if is_restart(exit.kind, exit.code) {
        abi::reload();
        return;
    }
    page.status.fail(&exit_message(exit.kind, &exit.reason), &[], Some((START_AGAIN, reload())));
}
