use std::io;
use std::net::IpAddr;
use std::sync::{Arc, PoisonError, RwLock};

use if_addrs::IfAddr;

use super::prefix::Prefix;

pub trait InterfaceSource: Send + Sync + 'static {
    fn snapshot(&self) -> io::Result<InterfaceTable>;
}

#[derive(Debug, Clone, Copy)]
pub struct SystemInterfaces;

impl InterfaceSource for SystemInterfaces {
    fn snapshot(&self) -> io::Result<InterfaceTable> {
        let prefixes =
            if_addrs::get_if_addrs()?.iter().map(|interface| on_link_prefix(&interface.addr)).collect();
        Ok(InterfaceTable::new(prefixes))
    }
}

fn on_link_prefix(address: &IfAddr) -> Prefix {
    match address {
        IfAddr::V4(v4) => Prefix::new(IpAddr::V4(v4.ip), v4.prefixlen),
        IfAddr::V6(v6) => Prefix::new(IpAddr::V6(v6.ip), v6.prefixlen),
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InterfaceTable {
    prefixes: Vec<Prefix>,
}

impl InterfaceTable {
    #[must_use]
    pub const fn new(prefixes: Vec<Prefix>) -> Self {
        Self { prefixes }
    }

    #[must_use]
    pub fn contains(&self, address: IpAddr) -> bool {
        self.prefixes.iter().any(|prefix| prefix.contains(address))
    }
}

#[derive(Debug, Clone, Default)]
pub struct Interfaces {
    table: Arc<RwLock<Arc<InterfaceTable>>>,
}

impl Interfaces {
    #[must_use]
    pub fn fixed(table: InterfaceTable) -> Self {
        Self { table: Arc::new(RwLock::new(Arc::new(table))) }
    }

    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn from_source(source: &impl InterfaceSource) -> io::Result<Self> {
        Ok(Self::fixed(source.snapshot()?))
    }

    pub fn replace(&self, table: InterfaceTable) {
        *self.table.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(table);
    }

    #[must_use]
    pub fn contains(&self, address: IpAddr) -> bool {
        self.table.read().unwrap_or_else(PoisonError::into_inner).contains(address)
    }

    #[must_use]
    pub fn handles(&self) -> usize {
        Arc::strong_count(&self.table)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    fn table(prefixes: &[Prefix]) -> InterfaceTable {
        InterfaceTable::new(prefixes.to_vec())
    }

    #[test]
    fn table_covers_the_whole_on_link_prefix_not_only_the_own_address() {
        let table = table(&[Prefix::new(ip("8.8.4.17"), 24), Prefix::new(ip("2606:4700:4700::5"), 64)]);
        assert!(table.contains(ip("8.8.4.17")));
        assert!(table.contains(ip("8.8.4.200")));
        assert!(!table.contains(ip("8.8.5.1")));
        assert!(table.contains(ip("2606:4700:4700::dead:beef")));
        assert!(!table.contains(ip("2606:4700:4701::1")));
    }

    #[test]
    fn empty_table_matches_nothing() {
        assert!(!InterfaceTable::default().contains(ip("8.8.8.8")));
        assert!(!Interfaces::empty().contains(ip("2606:4700::1")));
    }

    #[test]
    fn fixed_handle_serves_its_table_and_a_replacement_is_seen_by_every_clone() {
        let interfaces = Interfaces::fixed(table(&[Prefix::new(ip("8.8.4.4"), 32)]));
        let clone = interfaces.clone();
        assert!(interfaces.contains(ip("8.8.4.4")));
        assert!(!interfaces.contains(ip("8.8.4.5")));
        interfaces.replace(table(&[Prefix::new(ip("8.8.4.5"), 32)]));
        assert!(clone.contains(ip("8.8.4.5")));
        assert!(!clone.contains(ip("8.8.4.4")));
    }

    #[test]
    fn system_snapshot_lists_the_loopback_interface() {
        let interfaces = Interfaces::from_source(&SystemInterfaces).unwrap();
        assert!(interfaces.contains(ip("127.0.0.1")));
    }
}
