use super::header::HeaderTooLarge;
use super::http::HttpError;
use super::kwsparse::ImageError;
use super::layer::NotErofs;
use crate::platform::FileError;

const DEFAULT_ERROR_NAME: &str = "Error";
const IN_USE_NAME: &str = "DiskInUseError";
const UNAVAILABLE_NAME: &str = "OpfsUnavailableError";
const FORMAT_NAME: &str = "DataDiskFormatError";

#[derive(Debug, thiserror::Error)]
pub enum DiskError {
    #[error("{0}")]
    InUse(String),
    #[error("{0}")]
    Unavailable(String),
    #[error("{0}")]
    DataFormat(String),
    #[error(transparent)]
    File(#[from] FileError),
    #[error("{disk}: closed")]
    Closed { disk: String },
    #[error("{disk}: detached")]
    Detached { disk: String },
    #[error("{disk}: not formatted")]
    NotFormatted { disk: String },
    #[error("{disk}: bad size {size}")]
    BadSize { disk: String, size: u64 },
    #[error("{disk}: the size of a disk cannot be reduced ({from} to {to} bytes)")]
    Shrinks { disk: String, from: u64, to: u64 },
    #[error("{disk}: short write to extent {extent} ({written} of {wanted} bytes)")]
    ShortWrite { disk: String, extent: u64, written: usize, wanted: usize },
    #[error("{disk}: {call}() outside a format")]
    OutsideFormat { disk: String, call: &'static str },
    #[error("{disk}: block {block} is outside the disk")]
    BlockPastEnd { disk: String, block: u64 },
    #[error("{disk}: image block size {block_size}, need {wanted}")]
    ImageBlockSize { disk: String, block_size: usize, wanted: usize },
    #[error("template of the user disk: the block size is {block_size}, expected {wanted}")]
    TemplateBlockSize { block_size: usize, wanted: usize },
    #[error("read-only disk")]
    ReadOnly,
    #[error("{url}: the layer has {actual} bytes, the manifest lists {listed}")]
    LayerSize { url: String, actual: u64, listed: u64 },
    #[error(transparent)]
    Header(#[from] HeaderTooLarge),
    #[error(transparent)]
    Template(#[from] ImageError),
    #[error(transparent)]
    Layer(#[from] NotErofs),
    #[error(transparent)]
    Http(#[from] HttpError),
}

impl DiskError {
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::InUse(_) => IN_USE_NAME,
            Self::Unavailable(_) => UNAVAILABLE_NAME,
            Self::DataFormat(_) => FORMAT_NAME,
            Self::File(error) => &error.name,
            _ => DEFAULT_ERROR_NAME,
        }
    }

    #[must_use]
    pub fn is_known_notice(&self) -> bool {
        matches!(self, Self::InUse(_) | Self::Unavailable(_) | Self::DataFormat(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::FileErrorKind;

    #[test]
    fn names_the_errors_the_way_the_page_shows_them() {
        assert_eq!(DiskError::InUse("x".to_owned()).name(), "DiskInUseError");
        assert_eq!(DiskError::Unavailable("x".to_owned()).name(), "OpfsUnavailableError");
        assert_eq!(DiskError::DataFormat("x".to_owned()).name(), "DataDiskFormatError");
        assert_eq!(DiskError::ReadOnly.name(), "Error");
        let file = FileError {
            kind: FileErrorKind::Other,
            name: "QuotaExceededError".to_owned(),
            message: "full".to_owned(),
        };
        assert_eq!(DiskError::from(file).name(), "QuotaExceededError");
    }

    #[test]
    fn only_the_three_named_failures_are_notices_the_user_can_act_on() {
        assert!(DiskError::InUse(String::new()).is_known_notice());
        assert!(!DiskError::ReadOnly.is_known_notice());
    }
}
