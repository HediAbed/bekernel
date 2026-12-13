use std::fmt;
use std::path::{Component, Path};

use serde::{Deserialize, Serialize};

const SHA256_LENGTH: usize = 64;
const OPTION_PREFIX: char = '-';

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ValueError {
    #[error("{0:?} is not a SHA-256 of {SHA256_LENGTH} lowercase hexadecimal digits")]
    Sha256(String),
    #[error("{0:?} is not a path inside its repository")]
    Outside(String),
    #[error("{0:?} could be read as a command option")]
    OptionLike(String),
}

fn is_lower_hex(text: &str, length: usize) -> bool {
    text.len() == length && text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

macro_rules! text_value {
    ($name:ident) => {
        #[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize, Serialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);

        impl $name {
            #[must_use]
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl From<$name> for String {
            fn from(value: $name) -> Self {
                value.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(&self.0)
            }
        }
    };
}

text_value!(Sha256Hex);
text_value!(RelativePath);

impl TryFrom<String> for Sha256Hex {
    type Error = ValueError;

    fn try_from(value: String) -> Result<Self, ValueError> {
        if is_lower_hex(&value, SHA256_LENGTH) { Ok(Self(value)) } else { Err(ValueError::Sha256(value)) }
    }
}

impl TryFrom<String> for RelativePath {
    type Error = ValueError;

    fn try_from(value: String) -> Result<Self, ValueError> {
        let mut components = Path::new(&value).components().peekable();
        let inside =
            components.peek().is_some() && components.all(|part| matches!(part, Component::Normal(_)));
        if value.starts_with(OPTION_PREFIX) {
            Err(ValueError::OptionLike(value))
        } else if inside {
            Ok(Self(value))
        } else {
            Err(ValueError::Outside(value))
        }
    }
}

impl RelativePath {
    #[must_use]
    pub fn as_path(&self) -> &Path {
        Path::new(&self.0)
    }
}

impl AsRef<Path> for RelativePath {
    fn as_ref(&self) -> &Path {
        self.as_path()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIGEST: &str = "3ef745b6d1bbe3c0af1f96cb0ed5591bf7ea2d56";

    fn path(value: &str) -> Result<RelativePath, ValueError> {
        RelativePath::try_from(value.to_owned())
    }

    #[test]
    fn refuses_a_checksum_of_the_wrong_length() {
        assert!(Sha256Hex::try_from(DIGEST.to_owned()).is_err());
        assert!(Sha256Hex::try_from("a".repeat(SHA256_LENGTH)).is_ok());
    }

    #[test]
    fn accepts_paths_that_stay_inside() {
        assert_eq!(path("kernel/bekernel.wasm").unwrap().as_path(), Path::new("kernel/bekernel.wasm"));
        assert!(path("kernel").is_ok());
    }

    #[test]
    fn refuses_paths_that_leave_the_repository() {
        for value in ["/etc/passwd", "../outside", "kernel/../../outside", "./kernel", ""] {
            assert_eq!(path(value), Err(ValueError::Outside(value.to_owned())), "{value}");
        }
    }

    #[test]
    fn refuses_paths_a_command_would_read_as_an_option() {
        assert_eq!(path("--output=x"), Err(ValueError::OptionLike("--output=x".to_owned())));
        assert_eq!(path("-C"), Err(ValueError::OptionLike("-C".to_owned())));
    }
}
