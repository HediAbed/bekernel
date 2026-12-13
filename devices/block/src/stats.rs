use crate::request::Operation;
use crate::wire::put_u64;

const WORD_BYTES: usize = size_of::<u64>();
const COUNTERS: usize = 7;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    pub reads: u64,
    pub writes: u64,
    pub flushes: u64,
    pub discards: u64,
    pub asynchronous: u64,
    pub bytes_read: u64,
    pub bytes_written: u64,
}

impl Stats {
    pub(crate) fn record(&mut self, operation: Operation, bytes: u64) {
        match operation {
            Operation::Read => {
                self.reads = self.reads.saturating_add(1);
                self.bytes_read = self.bytes_read.saturating_add(bytes);
            }
            Operation::Write => {
                self.writes = self.writes.saturating_add(1);
                self.bytes_written = self.bytes_written.saturating_add(bytes);
            }
            Operation::Flush => self.flushes = self.flushes.saturating_add(1),
            Operation::Discard => self.discards = self.discards.saturating_add(1),
            Operation::WriteZeroes => {}
        }
    }

    pub(crate) fn record_asynchronous(&mut self) {
        self.asynchronous = self.asynchronous.saturating_add(1);
    }

    #[must_use]
    pub fn encode(&self) -> [u8; COUNTERS * WORD_BYTES] {
        let counters = [
            self.reads,
            self.writes,
            self.flushes,
            self.discards,
            self.asynchronous,
            self.bytes_read,
            self.bytes_written,
        ];
        let mut bytes = [0; COUNTERS * WORD_BYTES];
        for (index, counter) in counters.into_iter().enumerate() {
            put_u64(&mut bytes, index * WORD_BYTES, counter);
        }
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::u64_at;

    const BYTES: u64 = 4096;

    #[test]
    fn counts_each_operation_with_the_bytes_only_data_moves() {
        let mut stats = Stats::default();
        stats.record(Operation::Read, BYTES);
        stats.record(Operation::Read, BYTES);
        stats.record(Operation::Write, BYTES);
        stats.record(Operation::Flush, BYTES);
        stats.record(Operation::Discard, BYTES);
        stats.record(Operation::WriteZeroes, BYTES);
        let expected = Stats {
            reads: 2,
            writes: 1,
            flushes: 1,
            discards: 1,
            bytes_read: 2 * BYTES,
            bytes_written: BYTES,
            ..Stats::default()
        };
        assert_eq!(stats, expected);
    }

    #[test]
    fn stops_at_the_largest_count_instead_of_wrapping() {
        let mut stats =
            Stats { reads: u64::MAX, bytes_read: u64::MAX, asynchronous: u64::MAX, ..Stats::default() };
        stats.record(Operation::Read, 1);
        stats.record_asynchronous();
        assert_eq!((stats.reads, stats.bytes_read, stats.asynchronous), (u64::MAX, u64::MAX, u64::MAX));
    }

    #[test]
    fn encodes_the_counters_in_the_order_the_glue_names_them() {
        let stats = Stats {
            reads: 1,
            writes: 2,
            flushes: 3,
            discards: 4,
            asynchronous: 5,
            bytes_read: 6,
            bytes_written: 7,
        };
        let bytes = stats.encode();
        let words: Vec<u64> = (0..COUNTERS).map(|index| u64_at(&bytes, index * WORD_BYTES)).collect();
        assert_eq!(words, [1, 2, 3, 4, 5, 6, 7]);
    }
}
