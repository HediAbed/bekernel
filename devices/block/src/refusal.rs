use device_kit::GuestFault;
use device_kit::errno::{EFAULT, EINVAL, ENODEV};

const EIO: i64 = 5;
const ENOMEM: i64 = 12;
const EBUSY: i64 = 16;
const EROFS: i64 = 30;
const EOPNOTSUPP: i64 = 95;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error("the disk does not exist")]
    NoDisk,
    #[error("the request exceeds the size of the disk")]
    PastTheEnd,
    #[error("the disk is read-only")]
    ReadOnly,
    #[error("the disk does not support the operation")]
    Unsupported,
    #[error("the disk could not complete the request")]
    Failed,
    #[error("the host cannot store the segments of the request")]
    OutOfMemory,
    #[error("the request contains too many segments")]
    TooManySegments,
    #[error("too many requests are pending")]
    Busy,
    #[error("a host import failed during the request")]
    ImportFailed,
    #[error(transparent)]
    Fault(#[from] GuestFault),
}

impl Refusal {
    const fn errno(self) -> i64 {
        match self {
            Self::NoDisk => ENODEV,
            Self::PastTheEnd | Self::Failed | Self::ImportFailed => EIO,
            Self::ReadOnly => EROFS,
            Self::Unsupported => EOPNOTSUPP,
            Self::OutOfMemory => ENOMEM,
            Self::TooManySegments => EINVAL,
            Self::Busy => EBUSY,
            Self::Fault(_) => EFAULT,
        }
    }

    #[must_use]
    pub fn status(self) -> i32 {
        i32::try_from(-self.errno()).unwrap_or(i32::MIN)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAULT: GuestFault = GuestFault { address: 8, length: 4 };

    #[test]
    fn answers_the_negative_errno_the_kernel_expects() {
        let expected = [
            (Refusal::NoDisk, -19),
            (Refusal::PastTheEnd, -5),
            (Refusal::Failed, -5),
            (Refusal::ReadOnly, -30),
            (Refusal::Unsupported, -95),
            (Refusal::OutOfMemory, -12),
            (Refusal::TooManySegments, -22),
            (Refusal::Busy, -16),
            (Refusal::ImportFailed, -5),
            (Refusal::Fault(FAULT), -14),
        ];
        for (refusal, status) in expected {
            assert_eq!(refusal.status(), status, "{refusal}");
        }
    }
}
