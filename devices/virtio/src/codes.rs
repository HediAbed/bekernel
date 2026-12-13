use crate::transport::{QueueId, TransportError};

pub const NO_QUEUE: i32 = 0;

#[must_use]
pub fn refusal(error: TransportError) -> i32 {
    i32::try_from(-error.errno()).unwrap_or(i32::MIN)
}

#[must_use]
pub fn queue_result(result: Result<Option<QueueId>, TransportError>) -> i32 {
    match result {
        Ok(id) => id.and_then(|id| i32::try_from(id).ok()).unwrap_or(NO_QUEUE),
        Err(error) => refusal(error),
    }
}

#[must_use]
pub fn unit_result(result: Result<(), TransportError>) -> i32 {
    result.map_or_else(refusal, |()| 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refusals_are_the_negative_errno_the_kernel_expects() {
        assert_eq!(refusal(TransportError::NoDevice), -19);
        assert_eq!(refusal(TransportError::NoQueue), -2);
        assert_eq!(refusal(TransportError::Invalid), -22);
        assert_eq!(refusal(TransportError::Exhausted), -12);
        assert_eq!(unit_result(Ok(())), 0);
        assert_eq!(unit_result(Err(TransportError::Invalid)), -22);
    }

    #[test]
    fn a_queue_result_is_the_id_zero_for_no_queue_or_a_refusal() {
        assert_eq!(queue_result(Ok(Some(7))), 7);
        assert_eq!(queue_result(Ok(None)), 0);
        assert_eq!(queue_result(Err(TransportError::NoQueue)), -2);
        assert_eq!(queue_result(Ok(Some(QueueId::MAX >> 1))), i32::MAX);
    }
}
