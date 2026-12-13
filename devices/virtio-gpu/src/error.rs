use crate::wire::ResponseType;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum GpuError {
    #[error("the command is too short or contains a value that is out of range")]
    InvalidParameter,
    #[error("the scanout does not exist")]
    InvalidScanout,
    #[error("the resource does not exist or exists already")]
    InvalidResource,
    #[error("the device does not support the command")]
    Unspecified,
    #[error("the device does not have enough memory for the command")]
    OutOfMemory,
}

impl GpuError {
    #[must_use]
    pub const fn response_type(self) -> ResponseType {
        match self {
            Self::InvalidParameter => ResponseType::InvalidParameter,
            Self::InvalidScanout => ResponseType::InvalidScanout,
            Self::InvalidResource => ResponseType::InvalidResource,
            Self::Unspecified => ResponseType::Unspecified,
            Self::OutOfMemory => ResponseType::OutOfMemory,
        }
    }
}
