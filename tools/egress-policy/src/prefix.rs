use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

const IPV4_BITS: u32 = 32;
const IPV6_BITS: u32 = 128;
const UNSET_SEGMENT: u16 = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Prefix {
    address: IpAddr,
    length: u8,
}

impl Prefix {
    #[must_use]
    pub const fn new(address: IpAddr, length: u8) -> Self {
        Self { address, length }
    }

    #[must_use]
    pub const fn v4(first: u8, second: u8, third: u8, fourth: u8, length: u8) -> Self {
        Self::new(IpAddr::V4(Ipv4Addr::new(first, second, third, fourth)), length)
    }

    #[must_use]
    pub const fn v6(first: u16, second: u16, third: u16, length: u8) -> Self {
        let address = Ipv6Addr::new(
            first,
            second,
            third,
            UNSET_SEGMENT,
            UNSET_SEGMENT,
            UNSET_SEGMENT,
            UNSET_SEGMENT,
            UNSET_SEGMENT,
        );
        Self::new(IpAddr::V6(address), length)
    }

    #[must_use]
    pub fn contains(&self, address: IpAddr) -> bool {
        match (self.address, address) {
            (IpAddr::V4(network), IpAddr::V4(candidate)) => same_prefix(
                u128::from(u32::from(network)),
                u128::from(u32::from(candidate)),
                IPV4_BITS,
                self.length,
            ),
            (IpAddr::V6(network), IpAddr::V6(candidate)) => {
                same_prefix(u128::from(network), u128::from(candidate), IPV6_BITS, self.length)
            }
            _ => false,
        }
    }
}

fn same_prefix(network: u128, candidate: u128, bits: u32, length: u8) -> bool {
    let host_bits = bits.saturating_sub(u32::from(length));
    network.checked_shr(host_bits).unwrap_or_default() == candidate.checked_shr(host_bits).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn v4_prefix_matches_only_its_block() {
        let prefix = Prefix::v4(198, 18, 0, 0, 15);
        assert!(prefix.contains(ip("198.18.0.0")));
        assert!(prefix.contains(ip("198.19.255.255")));
        assert!(!prefix.contains(ip("198.20.0.0")));
        assert!(!prefix.contains(ip("198.17.255.255")));
    }

    #[test]
    fn host_bits_of_the_network_address_are_ignored() {
        let prefix = Prefix::new(ip("192.168.1.77"), 24);
        assert!(prefix.contains(ip("192.168.1.1")));
        assert!(!prefix.contains(ip("192.168.2.1")));
    }

    #[test]
    fn v6_prefix_matches_only_its_block() {
        let prefix = Prefix::v6(0x2001, 0xdb8, 0, 32);
        assert!(prefix.contains(ip("2001:db8::1")));
        assert!(prefix.contains(ip("2001:db8:ffff::1")));
        assert!(!prefix.contains(ip("2001:db9::1")));
    }

    #[test]
    fn prefix_never_matches_the_other_family() {
        assert!(!Prefix::v4(0, 0, 0, 0, 0).contains(ip("::1")));
        assert!(!Prefix::v6(0, 0, 0, 0).contains(ip("127.0.0.1")));
    }

    #[test]
    fn zero_length_matches_everything_and_full_length_matches_one_address() {
        assert!(Prefix::v4(0, 0, 0, 0, 0).contains(ip("8.8.8.8")));
        assert!(Prefix::v6(0, 0, 0, 0).contains(ip("2606:4700::1")));
        let single = Prefix::new(ip("10.1.2.3"), 32);
        assert!(single.contains(ip("10.1.2.3")));
        assert!(!single.contains(ip("10.1.2.4")));
        let single_v6 = Prefix::new(ip("2606:4700::5"), 128);
        assert!(single_v6.contains(ip("2606:4700::5")));
        assert!(!single_v6.contains(ip("2606:4700::6")));
    }

    #[test]
    fn oversized_length_degrades_to_an_exact_match() {
        let prefix = Prefix::new(ip("10.1.2.3"), u8::MAX);
        assert!(prefix.contains(ip("10.1.2.3")));
        assert!(!prefix.contains(ip("10.1.2.4")));
    }
}
