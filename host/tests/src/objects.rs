use std::cell::Cell;
use std::rc::Rc;

use host_browser::js::{self, Arg, Js};
use host_browser::{answer, on};

use crate::harness::{Case, Verdict, ensure, ensure_eq, sync};

const GREETING: &str = "h\u{e9}llo, \u{4e16}\u{754c}, \u{1f600}";
const LENGTH: &str = "length";
const MANY: u32 = 9;
const CALLED_WITH: u32 = 42;
const ANSWER: f64 = 5.0;
const FUNCTION: &str = "Function";

pub fn cases() -> Vec<Case> {
    vec![
        sync("carries text that is not ASCII to JavaScript and back unchanged", carries_text),
        sync("builds an array of more elements than one call takes", builds_long_arrays),
        sync("reads a member of an object and refuses a member of a number", refuses_members_of_primitives),
        sync("calls a function with its this and tells a function from other values", calls_functions),
        sync(
            "lets JavaScript call back into the module with the tag, the flag and the extra it was given",
            calls_back,
        ),
        sync("returns the value a callback answers with to the caller", answers_callbacks),
    ]
}

fn carries_text() -> Verdict {
    let sent = js::text(GREETING);
    ensure_eq(&sent.text().as_str(), &GREETING, "the text that came back")
}

fn builds_long_arrays() -> Verdict {
    let numbers: Vec<js::Value> = (0..MANY).map(|index| js::number(f64::from(index))).collect();
    let handles: Vec<_> = numbers.iter().map(js::Value::handle).collect();
    let array = js::array_of(&handles);
    let length = array.get(LENGTH).map_err(|_| "the array has no length".to_owned())?.number();
    ensure_eq(&length, &f64::from(MANY), "the length")?;
    let last = array
        .get_at(usize::try_from(MANY - 1).unwrap_or_default())
        .map_err(|_| "the last element is missing".to_owned())?
        .number();
    ensure_eq(&last, &f64::from(MANY - 1), "the last element")
}

fn refuses_members_of_primitives() -> Verdict {
    let number = js::number(1.0);
    ensure(number.get(LENGTH).is_err(), || "a member of a number was read".to_owned())?;
    let array = js::array_of(&[]);
    ensure_eq(
        &array.get(LENGTH).map_err(|_| "no length".to_owned())?.number(),
        &0.0,
        "the length of an empty array",
    )
}

fn calls_functions() -> Verdict {
    let numbers = js::array_of(&[js::number(1.0).into_handle(), js::number(2.0).into_handle()]);
    let joined = numbers.call("join", &[Arg::from("-")]).map_err(|_| "join threw".to_owned())?;
    ensure_eq(&joined.text().as_str(), &"1-2", "the joined text")?;
    let method = numbers.get("join").map_err(|_| "no join".to_owned())?;
    ensure(method.instance_of(FUNCTION), || "a method is not a function".to_owned())?;
    ensure(!numbers.instance_of(FUNCTION), || "an array is a function".to_owned())
}

fn calls_back() -> Verdict {
    let seen = Rc::new(Cell::new((false, 0, 0.0)));
    let record = Rc::clone(&seen);
    let tag = on(move |event| record.set((event.failed, event.extra, event.value().number())));
    let callback = js::callback(tag, true, CALLED_WITH);
    js::apply(callback.handle(), js::UNDEFINED, &[Arg::from(ANSWER)])
        .map_err(|_| "the callback threw".to_owned())?;
    ensure_eq(&seen.get(), &(true, CALLED_WITH, ANSWER), "what the callback saw")
}

fn answers_callbacks() -> Verdict {
    let tag = on(move |_| answer(js::number(ANSWER)));
    let callback = js::callback(tag, false, 0);
    let returned =
        js::apply(callback.handle(), js::UNDEFINED, &[]).map_err(|_| "the callback threw".to_owned())?;
    ensure_eq(&returned.number(), &ANSWER, "what the call returned")
}
