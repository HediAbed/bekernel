use device_kit::GuestFault;
use device_kit::errno::{EFAULT, EINVAL};

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SendError {
    #[error(transparent)]
    Fault(#[from] GuestFault),
    #[error("the payload of {length} bytes exceeds the packet size")]
    Oversized { length: usize },
}

impl SendError {
    #[must_use]
    pub const fn errno(self) -> i64 {
        match self {
            Self::Fault(_) => EFAULT,
            Self::Oversized { .. } => EINVAL,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_a_bad_address_with_efault_and_a_bad_size_with_einval() {
        let fault = SendError::from(GuestFault { address: 8, length: 4 });
        assert_eq!(fault.errno(), EFAULT);
        assert_eq!(SendError::Oversized { length: 1 }.errno(), EINVAL);
    }
}
