use std::fmt;

#[derive(Debug)]
pub struct Failure(pub String);

impl fmt::Display for Failure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl<E: std::error::Error> From<E> for Failure {
    fn from(error: E) -> Self {
        Self(error.to_string())
    }
}

pub type Outcome<T = ()> = Result<T, Failure>;

pub fn fail<T>(message: impl Into<String>) -> Outcome<T> {
    Err(Failure(message.into()))
}

pub fn ensure(condition: bool, message: impl FnOnce() -> String) -> Outcome {
    if condition { Ok(()) } else { fail(message()) }
}

pub fn ensure_eq<T: PartialEq + fmt::Debug>(
    actual: &T,
    expected: &T,
    what: impl FnOnce() -> String,
) -> Outcome {
    if actual == expected { Ok(()) } else { fail(format!("{}: {actual:?} instead of {expected:?}", what())) }
}
