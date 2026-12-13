use host_core::Handle;

use crate::abi::buffers::must;
use crate::js::{self, Arg, Js, Value};

const DOCUMENT: &str = "document";
const GET_ELEMENT_BY_ID: &str = "getElementById";
const TEXT_CONTENT: &str = "textContent";
const HIDDEN: &str = "hidden";
const DATASET: &str = "dataset";
const STATE: &str = "state";
const VALUE: &str = "value";
const REMOVE_ATTRIBUTE: &str = "removeAttribute";
const REPLACE_CHILDREN: &str = "replaceChildren";
const CREATE_ELEMENT: &str = "createElement";
const LIST_ITEM: &str = "li";
const ON_CLICK: &str = "onclick";
const FOCUS: &str = "focus";
const CLASS_LIST: &str = "classList";
const TOGGLE: &str = "toggle";
const ACTIVE_ELEMENT: &str = "activeElement";
const BODY: &str = "body";
const SET_POINTER_CAPTURE: &str = "setPointerCapture";
const CLIENT_WIDTH: &str = "clientWidth";
const CLIENT_HEIGHT: &str = "clientHeight";
const GET_CONTEXT: &str = "getContext";
const CONTEXT_KIND: &str = "2d";
const ALPHA: &str = "alpha";
const WIDTH: &str = "width";
const HEIGHT: &str = "height";
const UINT8_CLAMPED_ARRAY: &str = "Uint8ClampedArray";
const IMAGE_DATA: &str = "ImageData";
const PUT_IMAGE_DATA: &str = "putImageData";
const PREVENT_SCROLL: &str = "preventScroll";
const BUFFER: &str = "buffer";
const PUSH: &str = "push";
const LINE_SEPARATOR: &str = "\u{1f}";
const RGBA_BYTES: usize = 4;
const ORIGIN: u32 = 0;
const PROGRESS_VALUE: &str = "value";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElementKind {
    Any,
    Canvas,
    Paragraph,
    Progress,
    List,
    Button,
}

impl ElementKind {
    const fn class(self) -> &'static str {
        match self {
            Self::Any => "HTMLElement",
            Self::Canvas => "HTMLCanvasElement",
            Self::Paragraph => "HTMLParagraphElement",
            Self::Progress => "HTMLProgressElement",
            Self::List => "HTMLUListElement",
            Self::Button => "HTMLButtonElement",
        }
    }
}

fn document_handle() -> Handle {
    js::global(DOCUMENT)
}

#[must_use]
pub fn window() -> Handle {
    js::duplicate(js::GLOBAL)
}

#[must_use]
pub fn document() -> Handle {
    js::duplicate(document_handle())
}

#[must_use]
pub fn element_by_id(id: &str, kind: ElementKind) -> Option<Handle> {
    let found = document_handle().call(GET_ELEMENT_BY_ID, &[Arg::from(id)]).ok()?;
    (!found.is_undefined() && found.instance_of(kind.class())).then(|| found.into_handle())
}

pub fn set_text(target: Handle, text: &str) {
    must(target.set(TEXT_CONTENT, text));
}

pub fn set_hidden(target: Handle, hidden: bool) {
    must(target.set(HIDDEN, hidden));
}

pub fn set_state(target: Handle, state: &str) {
    must(must(target.get(DATASET)).set(STATE, state));
}

pub fn set_progress(target: Handle, fraction: Option<f64>) {
    match fraction {
        Some(fraction) => must(target.set(PROGRESS_VALUE, fraction)),
        None => drop(must(target.call(REMOVE_ATTRIBUTE, &[Arg::from(VALUE)]))),
    }
}

fn list_item(line: &str) -> Value {
    let item = must(document_handle().call(CREATE_ELEMENT, &[Arg::from(LIST_ITEM)]));
    must(item.set(TEXT_CONTENT, line));
    item
}

pub fn set_lines(target: Handle, joined: &str) {
    let items = js::array_of(&[]);
    for line in joined.split(LINE_SEPARATOR).filter(|_| !joined.is_empty()) {
        must(items.call(PUSH, &[Arg::from(&list_item(line))]));
    }
    let replace = must(target.get(REPLACE_CHILDREN));
    must(js::apply_array(replace.handle(), target, &items));
}

pub fn set_action(target: Handle, label: &str, tag: u32) {
    must(target.set(TEXT_CONTENT, label));
    must(target.set(ON_CLICK, &js::callback(tag, false, 0)));
    must(target.call(FOCUS, &[]));
}

pub fn toggle_class(target: Handle, class: &str, on: bool) {
    must(must(target.get(CLASS_LIST)).call(TOGGLE, &[Arg::from(class), Arg::from(on)]));
}

pub fn focus(target: Handle) {
    let options = must(js::object());
    must(options.set(PREVENT_SCROLL, true));
    must(target.call(FOCUS, &[Arg::from(&options)]));
}

#[must_use]
pub fn body_is_active() -> bool {
    let document = document_handle();
    let active = must(document.get(ACTIVE_ELEMENT));
    must(document.get(BODY)).is(active.handle())
}

pub fn capture_pointer(target: Handle, pointer: u32) {
    must(target.call(SET_POINTER_CAPTURE, &[Arg::from(pointer)]));
}

#[must_use]
pub fn client_width(target: Handle) -> f64 {
    must(target.get(CLIENT_WIDTH)).number()
}

#[must_use]
pub fn client_height(target: Handle) -> f64 {
    must(target.get(CLIENT_HEIGHT)).number()
}

#[must_use]
pub fn drawing_context(canvas: Handle) -> Option<Handle> {
    let options = must(js::object());
    must(options.set(ALPHA, false));
    let context = must(canvas.call(GET_CONTEXT, &[Arg::from(CONTEXT_KIND), Arg::from(&options)]));
    (!context.is_undefined()).then(|| context.into_handle())
}

pub fn resize_canvas(canvas: Handle, width: u32, height: u32) {
    must(canvas.set(WIDTH, width));
    must(canvas.set(HEIGHT, height));
}

pub fn put_pixels(context: Handle, pixels: &[u8], width: u32, height: u32) {
    let length = width as usize * height as usize * RGBA_BYTES;
    let memory = must(js::OWN_MEMORY.get(BUFFER));
    let bytes = must(js::construct_global(
        UINT8_CLAMPED_ARRAY,
        &[Arg::from(&memory), Arg::from(pixels.as_ptr().addr()), Arg::from(length)],
    ));
    let image =
        must(js::construct_global(IMAGE_DATA, &[Arg::from(&bytes), Arg::from(width), Arg::from(height)]));
    must(context.call(PUT_IMAGE_DATA, &[Arg::from(&image), Arg::from(ORIGIN), Arg::from(ORIGIN)]));
}

#[must_use]
pub fn text_of(text: Handle) -> String {
    text.text()
}
