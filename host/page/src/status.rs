use std::cell::Cell;
use std::rc::Rc;

use host_browser::abi::{self, ElementKind};
use host_browser::{Handle, on};

const FAILED_STATE: &str = "failed";
const LINE_SEPARATOR: &str = "\u{1f}";
const PANEL_ID: &str = "boot";
const MESSAGE_ID: &str = "boot-message";
const PROGRESS_ID: &str = "boot-progress";
const DETAILS_ID: &str = "boot-details";
const ACTION_ID: &str = "boot-action";
pub const DISPLAY_ID: &str = "display";

pub type Retry = Rc<dyn Fn()>;

#[derive(Debug, thiserror::Error)]
#[error("the page does not contain the element #{0}")]
pub struct PageError(pub &'static str);

pub fn element(id: &'static str, kind: ElementKind) -> Result<Handle, PageError> {
    abi::element_by_id(id, kind).ok_or(PageError(id))
}

#[derive(Debug)]
pub struct Status {
    panel: Handle,
    message: Handle,
    progress: Handle,
    details: Handle,
    action: Handle,
    failed: Cell<bool>,
}

impl Status {
    pub fn new() -> Result<Self, PageError> {
        Ok(Self {
            panel: element(PANEL_ID, ElementKind::Any)?,
            message: element(MESSAGE_ID, ElementKind::Paragraph)?,
            progress: element(PROGRESS_ID, ElementKind::Progress)?,
            details: element(DETAILS_ID, ElementKind::List)?,
            action: element(ACTION_ID, ElementKind::Button)?,
            failed: Cell::new(false),
        })
    }

    pub fn step(&self, text: &str, fraction: Option<f64>) {
        if self.failed.get() {
            return;
        }
        abi::set_hidden(self.panel, false);
        abi::set_text(self.message, text);
        abi::set_progress(self.progress, fraction);
    }

    pub fn fail(&self, text: &str, lines: &[String], next: Option<(&str, Retry)>) {
        self.failed.set(true);
        abi::set_hidden(self.panel, false);
        abi::set_state(self.panel, FAILED_STATE);
        abi::set_text(self.message, text);
        abi::set_hidden(self.progress, true);
        abi::set_lines(self.details, &lines.join(LINE_SEPARATOR));
        abi::set_hidden(self.details, lines.is_empty());
        abi::set_hidden(self.action, next.is_none());
        if let Some((label, run)) = next {
            abi::set_action(self.action, label, on(move |_| run()));
        }
    }

    pub fn hide(&self) {
        if !self.failed.get() {
            abi::set_hidden(self.panel, true);
        }
    }
}
