use std::collections::{BTreeMap, HashMap};

const OCTET_BITS: u32 = 8;
const OCTET_MASK: u32 = 0xff;
const IPV4_OCTETS: u32 = 4;
const MAX_OCTET_DIGITS: usize = 3;
const FAKE_NETWORK_BASE: u32 = (198 << 24) | (18 << 16);
const FAKE_ADDRESS_COUNT: u32 = 1 << 17;

#[must_use]
pub fn is_ipv4(text: &str) -> bool {
    let mut count = 0;
    for octet in text.split('.') {
        count += 1;
        let digits = octet.len();
        if digits == 0 || digits > MAX_OCTET_DIGITS || !octet.bytes().all(|byte| byte.is_ascii_digit()) {
            return false;
        }
    }
    count == IPV4_OCTETS
}

#[must_use]
pub fn ipv4_number(text: &str) -> u32 {
    text.split('.').fold(0, |value, octet| (value << OCTET_BITS) | octet.parse::<u32>().unwrap_or_default())
}

#[must_use]
pub fn ipv4_text(address: u32) -> String {
    (0..IPV4_OCTETS)
        .rev()
        .map(|index| ((address >> (index * OCTET_BITS)) & OCTET_MASK).to_string())
        .collect::<Vec<_>>()
        .join(".")
}

#[derive(Debug, Default)]
pub struct FakeAddressBook {
    addresses: HashMap<String, (u32, u64)>,
    order: BTreeMap<u64, String>,
    names: HashMap<u32, String>,
    stamp: u64,
    next: u32,
}

impl FakeAddressBook {
    #[must_use]
    pub fn new() -> Self {
        Self { next: 1, ..Self::default() }
    }

    fn stamped(&mut self) -> u64 {
        self.stamp += 1;
        self.stamp
    }

    pub fn touch(&mut self, name: &str, address: u32) {
        if let Some((_, stamp)) = self.addresses.remove(name) {
            self.order.remove(&stamp);
        }
        let stamp = self.stamped();
        self.addresses.insert(name.to_owned(), (address, stamp));
        self.order.insert(stamp, name.to_owned());
    }

    #[must_use]
    pub fn name_of(&self, address: u32) -> Option<&str> {
        self.names.get(&address).map(String::as_str)
    }

    pub fn address_of(&mut self, name: &str) -> String {
        if let Some(&(known, _)) = self.addresses.get(name) {
            self.touch(name, known);
            return ipv4_text(known);
        }
        let address = self.assign();
        self.touch(name, address);
        self.names.insert(address, name.to_owned());
        ipv4_text(address)
    }

    fn assign(&mut self) -> u32 {
        if self.next < FAKE_ADDRESS_COUNT {
            let address = FAKE_NETWORK_BASE + self.next;
            self.next += 1;
            return address;
        }
        let Some((_, oldest)) = self.order.pop_first() else { return FAKE_NETWORK_BASE };
        let (address, _) = self.addresses.remove(&oldest).unwrap_or_default();
        self.names.remove(&address);
        address
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn four_groups_of_one_to_three_digits_are_an_address() {
        for text in ["1.2.3.4", "255.255.255.255", "999.1.1.1", "0.0.0.0"] {
            assert!(is_ipv4(text), "{text}");
        }
        for text in
            ["", "1.2.3", "1.2.3.4.5", "1.2.3.", "a.b.c.d", "1234.1.1.1", "1.2.3.4 ", "1..2.3", "+1.2.3.4"]
        {
            assert!(!is_ipv4(text), "{text}");
        }
    }

    #[test]
    fn an_address_is_its_four_octets_and_back() {
        assert_eq!(ipv4_number("10.0.2.15"), 0x0a00_020f);
        assert_eq!(ipv4_text(0x0a00_020f), "10.0.2.15");
        assert_eq!(ipv4_text(ipv4_number("198.18.0.1")), "198.18.0.1");
    }

    #[test]
    fn a_name_gets_an_address_in_the_fake_network_and_keeps_it() {
        let mut book = FakeAddressBook::new();
        assert_eq!(book.address_of("example.org"), "198.18.0.1");
        assert_eq!(book.address_of("example.net"), "198.18.0.2");
        assert_eq!(book.address_of("example.org"), "198.18.0.1");
        assert_eq!(book.name_of(ipv4_number("198.18.0.2")), Some("example.net"));
        assert_eq!(book.name_of(ipv4_number("198.18.0.3")), None);
    }

    #[test]
    fn when_the_network_is_used_up_the_least_recently_used_address_is_reused() {
        let mut book = FakeAddressBook::new();
        for index in 1..FAKE_ADDRESS_COUNT {
            book.address_of(&format!("host{index}"));
        }
        assert_eq!(book.address_of("host1"), "198.18.0.1");
        let reused = book.address_of("newcomer");
        assert_eq!(reused, ipv4_text(FAKE_NETWORK_BASE + 2));
        assert_eq!(book.name_of(FAKE_NETWORK_BASE + 2), Some("newcomer"));
        assert_eq!(book.address_of("host2"), ipv4_text(FAKE_NETWORK_BASE + 3));
    }

    #[test]
    fn touching_a_name_moves_it_to_the_back_of_the_reuse_order() {
        let mut book = FakeAddressBook::new();
        for index in 1..FAKE_ADDRESS_COUNT {
            book.address_of(&format!("host{index}"));
        }
        book.touch("host1", FAKE_NETWORK_BASE + 1);
        assert_eq!(book.address_of("newcomer"), ipv4_text(FAKE_NETWORK_BASE + 2));
    }
}
