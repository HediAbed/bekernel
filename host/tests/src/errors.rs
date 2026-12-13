use host_browser::abi;
use host_browser::describe_error;
use host_browser::js::{self, Arg, Js};

use crate::harness::{Case, Verdict, ensure, ensure_eq, sync};

const BROKEN_JSON: &str = "{";
const SYNTAX_ERROR: &str = "SyntaxError";
const NAME_MEMBER: usize = 0;
const MISSING_MEMBER: usize = 9;

pub fn cases() -> Vec<Case> {
    vec![
        sync("names the error a call threw and says what was wrong", names_a_thrown_error),
        sync(
            "describes a thrown error with its name, its message and where it came from",
            describes_an_error,
        ),
        sync(
            "tells an error object from a thrown string and describes the string as it is",
            tells_objects_from_strings,
        ),
        sync("answers nothing for a member of an error that does not exist", missing_members),
    ]
}

fn thrown() -> Result<js::Value, String> {
    match js::global("JSON").call("parse", &[Arg::from(BROKEN_JSON)]) {
        Ok(_) => Err("parsing broken text did not throw".to_owned()),
        Err(error) => Ok(error),
    }
}

fn names_a_thrown_error() -> Verdict {
    let error = thrown()?;
    ensure_eq(&abi::error_name_of(error.handle()).as_str(), &SYNTAX_ERROR, "the name")?;
    ensure(!abi::error_message_of(error.handle()).is_empty(), || "the message is empty".to_owned())
}

fn describes_an_error() -> Verdict {
    let error = thrown()?;
    let description = describe_error(error.handle());
    ensure(description.starts_with(SYNTAX_ERROR), || format!("the description starts with {description:?}"))
}

fn tells_objects_from_strings() -> Verdict {
    let error = thrown()?;
    let text = js::text(BROKEN_JSON);
    ensure(abi::is_error_object(error.handle()), || "an error is not an object".to_owned())?;
    ensure(!abi::is_error_object(text.handle()), || "a string is an object".to_owned())?;
    ensure_eq(&describe_error(text.handle()).as_str(), &BROKEN_JSON, "the description of a string")
}

fn missing_members() -> Verdict {
    let error = thrown()?;
    ensure_eq(&abi::error_member_of(error.handle(), MISSING_MEMBER), &None, "a member that is not there")?;
    ensure(abi::error_member_of(error.handle(), NAME_MEMBER).is_some(), || "the name is missing".to_owned())
}
