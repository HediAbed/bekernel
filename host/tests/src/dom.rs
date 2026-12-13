use std::cell::Cell;
use std::rc::Rc;

use host_browser::abi::{self, ElementKind, LISTEN_ACTIVE};
use host_browser::js::{self, Arg, Js, Value};
use host_browser::{Handle, on, prevent_default};

use crate::harness::{Case, Verdict, ensure, ensure_eq, sync};

const DOCUMENT: &str = "document";
const BODY: &str = "body";
const CREATE: &str = "createElement";
const APPEND: &str = "appendChild";
const ID: &str = "id";
const TEXT_CONTENT: &str = "textContent";
const HIDDEN: &str = "hidden";
const VALUE: &str = "value";
const CHILDREN: &str = "children";
const LENGTH: &str = "length";
const CLASS_NAME: &str = "className";
const CLICK: &str = "click";
const DISPATCH: &str = "dispatchEvent";
const EVENT: &str = "Event";
const PING: &str = "ping";
const CANCELABLE: &str = "cancelable";
const DEFAULT_PREVENTED: &str = "defaultPrevented";
const LINE_SEPARATOR: &str = "\u{1f}";
const HALF: f64 = 0.5;

pub fn cases() -> Vec<Case> {
    vec![
        sync("finds an element by its id only when it is of the kind asked for", finds_elements_by_kind),
        sync("sets the text, the hidden flag and the state of an element", sets_text_hidden_and_state),
        sync("shows a fraction on a progress bar and an unknown amount without one", shows_progress),
        sync("shows one list item per line and none for no text", shows_lines),
        sync("switches a class on and off", toggles_classes),
        sync("runs the handler of a button when it is clicked", clicks_a_button),
        sync(
            "tells the page to keep the default action when the handler asks for it and stops listening when told",
            listens_and_stops,
        ),
    ]
}

fn page_element(tag: &'static str, id: &str) -> Result<Value, String> {
    let created =
        js::global(DOCUMENT).call(CREATE, &[Arg::from(tag)]).map_err(|_| "createElement threw".to_owned())?;
    created.set(ID, id).map_err(|_| "no id".to_owned())?;
    let body = js::global(DOCUMENT).get(BODY).map_err(|_| "no body".to_owned())?;
    body.call(APPEND, &[Arg::from(&created)]).map_err(|_| "appendChild threw".to_owned())?;
    Ok(created)
}

fn finds_elements_by_kind() -> Verdict {
    let _canvas = page_element("canvas", "found-canvas")?;
    let canvas = abi::element_by_id("found-canvas", ElementKind::Canvas);
    let as_button = abi::element_by_id("found-canvas", ElementKind::Button);
    let absent = abi::element_by_id("not-in-the-page", ElementKind::Any);
    ensure(canvas.is_some(), || "the canvas was not found as a canvas".to_owned())?;
    ensure(as_button.is_none(), || "the canvas was found as a button".to_owned())?;
    ensure(absent.is_none(), || "an element that is not there was found".to_owned())
}

fn sets_text_hidden_and_state() -> Verdict {
    let paragraph = page_element("p", "text-target")?;
    abi::set_text(paragraph.handle(), "hello");
    abi::set_hidden(paragraph.handle(), true);
    abi::set_state(paragraph.handle(), "busy");
    let text = paragraph.get(TEXT_CONTENT).map_err(|_| "no text".to_owned())?.text();
    let hidden = paragraph.get(HIDDEN).map_err(|_| "no hidden".to_owned())?.truthy();
    let state = paragraph
        .get("dataset")
        .and_then(|data| data.get("state"))
        .map_err(|_| "no state".to_owned())?
        .text();
    ensure_eq(
        &(text.as_str(), hidden, state.as_str()),
        &("hello", true, "busy"),
        "text, hidden flag and state",
    )
}

fn shows_progress() -> Verdict {
    let bar = page_element("progress", "progress-target")?;
    abi::set_progress(bar.handle(), Some(HALF));
    ensure_eq(&bar.get(VALUE).map_err(|_| "no value".to_owned())?.number(), &HALF, "the value of the bar")?;
    abi::set_progress(bar.handle(), None);
    let indeterminate =
        bar.call("hasAttribute", &[Arg::from(VALUE)]).map_err(|_| "no attribute".to_owned())?;
    ensure(!indeterminate.truthy(), || "an unknown amount left a value on the bar".to_owned())
}

fn item_count(list: &Value) -> Result<f64, String> {
    Ok(list
        .get(CHILDREN)
        .and_then(|children| children.get(LENGTH))
        .map_err(|_| "no children".to_owned())?
        .number())
}

fn shows_lines() -> Verdict {
    let list = page_element("ul", "lines-target")?;
    abi::set_lines(list.handle(), &["one", "two", "three"].join(LINE_SEPARATOR));
    ensure_eq(&item_count(&list)?, &3.0, "the items for three lines")?;
    abi::set_lines(list.handle(), "");
    ensure_eq(&item_count(&list)?, &0.0, "the items for no text")
}

fn toggles_classes() -> Verdict {
    let target = page_element("div", "class-target")?;
    abi::toggle_class(target.handle(), "marked", true);
    let marked = target.get(CLASS_NAME).map_err(|_| "no class".to_owned())?.text();
    abi::toggle_class(target.handle(), "marked", false);
    let cleared = target.get(CLASS_NAME).map_err(|_| "no class".to_owned())?.text();
    ensure_eq(&(marked.as_str(), cleared.as_str()), &("marked", ""), "the class before and after")
}

fn clicks_a_button() -> Verdict {
    let button = page_element("button", "action-target")?;
    let clicks = Rc::new(Cell::new(0_u32));
    let counted = Rc::clone(&clicks);
    let tag = on(move |_| counted.set(counted.get() + 1));
    abi::set_action(button.handle(), "Go", tag);
    button.call(CLICK, &[]).map_err(|_| "click threw".to_owned())?;
    let label = button.get(TEXT_CONTENT).map_err(|_| "no label".to_owned())?.text();
    ensure_eq(&(clicks.get(), label.as_str()), &(1, "Go"), "the clicks and the label")
}

fn dispatch(target: Handle) -> Result<bool, String> {
    let options = js::object().map_err(|_| "no options".to_owned())?;
    options.set(CANCELABLE, true).map_err(|_| "no cancelable".to_owned())?;
    let event = js::construct_global(EVENT, &[Arg::from(PING), Arg::from(&options)])
        .map_err(|_| "no event".to_owned())?;
    target.call(DISPATCH, &[Arg::from(&event)]).map_err(|_| "dispatchEvent threw".to_owned())?;
    Ok(event.get(DEFAULT_PREVENTED).map_err(|_| "no flag".to_owned())?.truthy())
}

fn listens_and_stops() -> Verdict {
    let target = page_element("div", "listen-target")?;
    let heard = Rc::new(Cell::new(0_u32));
    let counted = Rc::clone(&heard);
    let tag = on(move |_| {
        counted.set(counted.get() + 1);
        prevent_default();
    });
    let registration = abi::listen(target.handle(), PING, tag, LISTEN_ACTIVE);
    let prevented = dispatch(target.handle())?;
    abi::unlisten(registration);
    let prevented_after = dispatch(target.handle())?;
    ensure_eq(
        &(heard.get(), prevented, prevented_after),
        &(1, true, false),
        "events heard, prevented, prevented after",
    )
}
