use std::rc::Rc;

use host_browser::abi::{self, LISTEN_ACTIVE};
use host_browser::{Event, Handle, executor, on, prevent_default, request};

use host_core::{ReadAccess, ReadGate, SharedClipboard};

use crate::events;
use crate::page::Page;

#[derive(Debug, Default)]
pub struct ClipboardState {
    pub gate: ReadGate,
    pub shared: SharedClipboard,
    pub listeners: Vec<Handle>,
}

async fn read_clipboard() -> Option<String> {
    let (tag, text) = request(|event| {
        if event.failed {
            return None;
        }
        Some(abi::text_of(event.value()))
    });
    abi::start_clipboard_read(tag);
    text.await
}

impl Page {
    pub fn start_clipboard(self: &Rc<Self>) {
        let document = abi::document();
        let window = abi::window();
        let pasted = self.listen(document, "paste", LISTEN_ACTIVE, Self::on_paste);
        let focused = self.listen(window, "focus", 0, |page, _| {
            let page = Rc::clone(page);
            executor().spawn(async move { page.offer_user_clipboard().await });
        });
        self.clipboard.borrow_mut().listeners.extend([pasted, focused]);
        self.detect_clipboard_access();
    }

    fn detect_clipboard_access(self: &Rc<Self>) {
        if !abi::can_read_clipboard() {
            return;
        }
        let weak = Rc::downgrade(self);
        let tag = on(move |event| {
            let Some(page) = weak.upgrade() else { return };
            let access =
                if event.failed { ReadAccess::Unavailable } else { ReadAccess::from_permission(event.extra) };
            page.clipboard.borrow_mut().gate.learned(access);
        });
        abi::watch_clipboard_permission(tag);
    }

    pub fn dispose_clipboard(&self) {
        for listener in std::mem::take(&mut self.clipboard.borrow_mut().listeners) {
            abi::unlisten(listener);
        }
        self.release_held_keys();
    }

    pub fn on_user_action(self: &Rc<Self>) {
        let page = Rc::clone(self);
        executor().spawn(async move { page.ask_for_read_access().await });
        let unwritten = self.clipboard.borrow().shared.unwritten();
        if let Some(text) = unwritten {
            self.to_user(&text);
        }
        self.start_audio_on_action();
    }

    fn on_paste(self: &Rc<Self>, event: Event) {
        prevent_default();
        let text = events::pasted_text(event.value());
        self.clipboard.borrow_mut().shared.pasted(&text);
        let page = Rc::clone(self);
        executor().spawn(async move {
            page.send_to_desktop(&text).await;
            page.release_held_keys();
        });
    }

    async fn ask_for_read_access(self: &Rc<Self>) {
        if !self.clipboard.borrow_mut().gate.start_asking() {
            return;
        }
        let text = read_clipboard().await;
        self.clipboard.borrow_mut().gate.answered(text.is_some());
        if let Some(text) = text {
            self.offer(&text).await;
        }
    }

    async fn offer_user_clipboard(self: &Rc<Self>) {
        if !self.clipboard.borrow().gate.may_read() {
            return;
        }
        if let Some(text) = read_clipboard().await {
            self.offer(&text).await;
        }
    }

    async fn offer(self: &Rc<Self>, text: &str) {
        if !self.clipboard.borrow_mut().shared.offered(text) {
            return;
        }
        self.send_to_desktop(text).await;
    }

    async fn send_to_desktop(self: &Rc<Self>, text: &str) {
        let Some(session) = self.session() else { return };
        if let Err(error) = session.send_clipboard(text).await {
            abi::write_console(
                abi::ConsoleLevel::Info,
                &format!("[clipboard] the text could not be copied to the desktop: {error}"),
            );
        }
    }

    pub fn to_user(self: &Rc<Self>, text: &str) {
        self.clipboard.borrow_mut().shared.arrived(text);
        if !abi::can_write_clipboard() {
            return;
        }
        let weak = Rc::downgrade(self);
        let kept = text.to_owned();
        let (tag, outcome) = request(|event| event.failed);
        abi::start_clipboard_write(text, tag);
        executor().spawn(async move {
            if outcome.await
                && let Some(page) = weak.upgrade()
            {
                page.clipboard.borrow_mut().shared.write_failed(kept);
            }
        });
    }
}
