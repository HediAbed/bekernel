pub const STREAM_BUFFER_PACKETS: usize = 128;
pub const INBOUND_CAPACITY_PACKETS: usize = 2 * STREAM_BUFFER_PACKETS;
const CONTINUE_INTERVAL_PACKETS: usize = STREAM_BUFFER_PACKETS / 2;

#[must_use]
pub fn credit_remaining(queued: usize) -> u32 {
    u32::try_from(STREAM_BUFFER_PACKETS.saturating_sub(queued)).unwrap_or_default()
}

#[derive(Debug, Default)]
pub struct CreditWindow {
    written: usize,
}

impl CreditWindow {
    pub fn record_write(&mut self, queued: usize) -> Option<u32> {
        self.written += 1;
        if self.written < CONTINUE_INTERVAL_PACKETS {
            return None;
        }
        self.written = 0;
        Some(credit_remaining(queued))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credit_is_buffer_minus_queued() {
        assert_eq!(credit_remaining(0), 128);
        assert_eq!(credit_remaining(40), 88);
        assert_eq!(credit_remaining(128), 0);
    }

    #[test]
    fn credit_never_underflows() {
        assert_eq!(credit_remaining(500), 0);
    }

    #[test]
    fn grant_is_issued_after_half_the_buffer_has_been_written() {
        let mut window = CreditWindow::default();
        for _ in 0..CONTINUE_INTERVAL_PACKETS - 1 {
            assert_eq!(window.record_write(0), None);
        }
        assert_eq!(window.record_write(0), Some(128));
    }

    #[test]
    fn grant_reflects_the_queue_at_the_moment_it_is_issued() {
        let mut window = CreditWindow::default();
        for _ in 0..CONTINUE_INTERVAL_PACKETS - 1 {
            window.record_write(0);
        }
        assert_eq!(window.record_write(30), Some(98));
    }

    #[test]
    fn window_restarts_after_each_grant() {
        let mut window = CreditWindow::default();
        for round in 0..3 {
            for _ in 0..CONTINUE_INTERVAL_PACKETS - 1 {
                assert_eq!(window.record_write(0), None, "round {round}");
            }
            assert_eq!(window.record_write(0), Some(128), "round {round}");
        }
    }
}
