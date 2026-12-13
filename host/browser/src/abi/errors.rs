use host_core::Handle;

use crate::js::{self, Arg, Js};

const NAME: &str = "name";
const MESSAGE: &str = "message";
const STACK: &str = "stack";
const MEMBERS: [&str; 3] = [NAME, MESSAGE, STACK];
const STRING: &str = "String";

#[must_use]
pub fn error_name_of(error: Handle) -> String {
    error.get(NAME).map_or_default(|name| name.text())
}

#[must_use]
pub fn error_message_of(error: Handle) -> String {
    error.get(MESSAGE).map_or_default(|message| message.text())
}

#[must_use]
pub fn error_member_of(error: Handle, member: usize) -> Option<String> {
    let value = error.get(MEMBERS.get(member).copied()?).ok()?;
    is_string(value.handle()).then(|| value.text())
}

fn is_string(value: Handle) -> bool {
    js::apply(js::global(STRING), js::UNDEFINED, &[Arg::Handle(value)]).is_ok_and(|text| text.is(value))
}

#[must_use]
pub fn is_error_object(error: Handle) -> bool {
    js::is_object(error)
}

#[must_use]
pub fn error_string_of(error: Handle) -> String {
    error.text()
}
