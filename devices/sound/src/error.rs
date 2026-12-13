use device_kit::GuestFault;
use device_kit::errno::{EFAULT, EINVAL};

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FormatError {
    #[error("the sample rate of {0} Hz is not supported")]
    Rate(u32),
    #[error("{0} channels are not supported")]
    Channels(u32),
    #[error("the ALSA format {0} is neither U8 nor S16_LE")]
    Sample(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EventError {
    #[error("{0} is not a sound event")]
    Unknown(u32),
    #[error(transparent)]
    Format(#[from] FormatError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum WriteError {
    #[error("the guest sent sound data before it set a format")]
    NotPrepared,
    #[error("the guest sent {bytes} bytes, which exceeds the buffer size")]
    TooLong { bytes: u64 },
    #[error(transparent)]
    Fault(#[from] GuestFault),
}

impl WriteError {
    #[must_use]
    pub const fn errno(self) -> i64 {
        match self {
            Self::NotPrepared | Self::TooLong { .. } => EINVAL,
            Self::Fault(_) => EFAULT,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_a_bad_address_with_efault_and_a_bad_request_with_einval() {
        let fault = WriteError::from(GuestFault { address: 8, length: 4 });
        assert_eq!(fault.errno(), EFAULT);
        assert_eq!(WriteError::NotPrepared.errno(), EINVAL);
        assert_eq!(WriteError::TooLong { bytes: 1 }.errno(), EINVAL);
    }
}
