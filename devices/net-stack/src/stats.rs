use std::cell::Cell;

pub const STAT_WORDS: usize = 5;
pub const TUNNEL_STAT_WORDS: usize = 14;

#[derive(Debug, Default)]
pub struct Counter(Cell<u64>);

impl Counter {
    pub fn get(&self) -> u64 {
        self.0.get()
    }

    pub fn bump(&self) {
        self.add(1);
    }

    pub fn add(&self, amount: u64) {
        self.0.set(self.0.get().wrapping_add(amount));
    }
}

#[derive(Debug, Default)]
pub struct Stats {
    pub rx: Counter,
    pub tx: Counter,
    pub tcp_opened: Counter,
    pub udp_opened: Counter,
    pub dns: Counter,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TunnelMode {
    Address,
    #[default]
    Rewrite,
}

#[derive(Debug, Default)]
pub struct TunnelStats {
    pub tx: Counter,
    pub tx_bytes: Counter,
    pub rx: Counter,
    pub rx_bytes: Counter,
    pub no_route: Counter,
    pub frag_needed: Counter,
    pub segmented: Counter,
    pub fragmented: Counter,
    pub dropped: Counter,
    pub mode: Cell<TunnelMode>,
    pub passed: Counter,
    pub bad_source: Counter,
    pub dns_forwarded: Counter,
    pub dns_failed: Counter,
}

impl Stats {
    pub fn words(&self) -> [u64; STAT_WORDS] {
        [self.rx.get(), self.tx.get(), self.tcp_opened.get(), self.udp_opened.get(), self.dns.get()]
    }
}

impl TunnelStats {
    pub fn words(&self) -> [u64; TUNNEL_STAT_WORDS] {
        let mode = u64::from(self.mode.get() == TunnelMode::Address);
        [
            self.tx.get(),
            self.tx_bytes.get(),
            self.rx.get(),
            self.rx_bytes.get(),
            self.no_route.get(),
            self.frag_needed.get(),
            self.segmented.get(),
            self.fragmented.get(),
            self.dropped.get(),
            mode,
            self.passed.get(),
            self.bad_source.get(),
            self.dns_forwarded.get(),
            self.dns_failed.get(),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tunnel_mode_is_exported_as_a_flag() {
        let stats = TunnelStats::default();
        stats.mode.set(TunnelMode::Address);
        assert_eq!(stats.words()[9], 1);
        assert_eq!(TunnelStats::default().words()[9], 0);
    }

    #[test]
    fn counters_count_through_shared_references() {
        let stats = Stats::default();
        stats.rx.bump();
        stats.tx.add(5);
        assert_eq!(stats.words(), [1, 5, 0, 0, 0]);
    }
}
