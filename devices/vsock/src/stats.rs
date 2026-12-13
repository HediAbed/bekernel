pub const COUNTERS: usize = 5;
pub const COUNTER_BYTES: usize = 8;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    pub from_guest: u64,
    pub from_guest_bytes: u64,
    pub to_guest: u64,
    pub to_guest_bytes: u64,
    pub refused: u64,
}

fn widened(bytes: usize) -> u64 {
    u64::try_from(bytes).unwrap_or(u64::MAX)
}

impl Stats {
    pub fn record_sent(&mut self, bytes: usize) {
        self.from_guest = self.from_guest.saturating_add(1);
        self.from_guest_bytes = self.from_guest_bytes.saturating_add(widened(bytes));
    }

    pub fn record_taken(&mut self, bytes: usize) {
        self.to_guest = self.to_guest.saturating_add(1);
        self.to_guest_bytes = self.to_guest_bytes.saturating_add(widened(bytes));
    }

    pub fn record_refused(&mut self) {
        self.refused = self.refused.saturating_add(1);
    }

    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let counters: [u64; COUNTERS] =
            [self.from_guest, self.from_guest_bytes, self.to_guest, self.to_guest_bytes, self.refused];
        counters.iter().flat_map(|counter| counter.to_le_bytes()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PACKET_BYTES: usize = 60;
    const REPLY_BYTES: usize = 44;

    #[test]
    fn counts_packets_and_their_bytes_by_direction() {
        let mut stats = Stats::default();
        stats.record_sent(PACKET_BYTES);
        stats.record_sent(PACKET_BYTES);
        stats.record_taken(REPLY_BYTES);
        stats.record_refused();
        assert_eq!(
            stats,
            Stats { from_guest: 2, from_guest_bytes: 120, to_guest: 1, to_guest_bytes: 44, refused: 1 }
        );
    }

    #[test]
    fn encodes_the_five_counters_in_declaration_order_as_little_endian_words() {
        let stats = Stats { from_guest: 1, from_guest_bytes: 2, to_guest: 3, to_guest_bytes: 4, refused: 5 };
        let bytes = stats.encode();
        assert_eq!(bytes.len(), COUNTERS * COUNTER_BYTES);
        let words: Vec<u64> =
            bytes.chunks(COUNTER_BYTES).map(|word| u64::from_le_bytes(word.try_into().unwrap())).collect();
        assert_eq!(words, [1, 2, 3, 4, 5]);
    }

    #[test]
    fn a_counter_stops_at_its_largest_value() {
        let mut stats = Stats { from_guest: u64::MAX, from_guest_bytes: u64::MAX, ..Stats::default() };
        stats.record_sent(PACKET_BYTES);
        assert_eq!((stats.from_guest, stats.from_guest_bytes), (u64::MAX, u64::MAX));
    }
}
