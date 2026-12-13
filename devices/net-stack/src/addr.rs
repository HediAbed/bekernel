pub const NETWORK: u32 = 0x0a00_0200;
pub const MASK: u32 = 0xffff_ff00;
pub const GATEWAY: u32 = 0x0a00_0202;
pub const DNS: u32 = 0x0a00_0203;
pub const GUEST: u32 = 0x0a00_020f;
pub const BROADCAST: u32 = 0xffff_ffff;
pub const QUAD100: u32 = 0x6464_6464;
pub const LOOPBACK_HOST: &str = "127.0.0.1";
pub const GATEWAY_MAC: [u8; MAC_LEN] = [0x52, 0x55, 0x0a, 0x00, 0x02, 0x02];
pub const BROADCAST_MAC: [u8; MAC_LEN] = [0xff; MAC_LEN];
pub const MAC_LEN: usize = 6;
const OCTET_COUNT: usize = 4;
const OCTET_BITS: u32 = 8;
const OCTET_MASK: u32 = 0xff;
const FIRST_OCTET_SHIFT: u32 = 24;
const SECOND_OCTET_SHIFT: u32 = 16;
const CLASS_SHIFT: u32 = 28;
const MULTICAST_CLASS: u32 = 14;
const ZERO_NET: u32 = 0;
const LOOPBACK_NET: u32 = 127;
const WISP_SHIFT: u32 = 17;
const WISP_PREFIX: u32 = 0x6309;
const FETCH_SHIFT: u32 = 8;
const FETCH_PREFIX: u32 = 0x00c6_3364;

pub fn in_subnet(address: u32) -> bool {
    address & MASK == NETWORK
}

pub fn octets(address: u32) -> [u32; OCTET_COUNT] {
    [
        address >> FIRST_OCTET_SHIFT,
        (address >> SECOND_OCTET_SHIFT) & OCTET_MASK,
        (address >> OCTET_BITS) & OCTET_MASK,
        address & OCTET_MASK,
    ]
}

pub fn dotted(address: u32) -> String {
    let [first, second, third, fourth] = octets(address);
    format!("{first}.{second}.{third}.{fourth}")
}

fn in_zero_or_loopback(address: u32) -> bool {
    let first = address >> FIRST_OCTET_SHIFT;
    first == ZERO_NET || first == LOOPBACK_NET
}

pub fn is_multicast(address: u32) -> bool {
    address >> CLASS_SHIFT == MULTICAST_CLASS
}

pub fn in_backend_names(address: u32) -> bool {
    address >> WISP_SHIFT == WISP_PREFIX || address >> FETCH_SHIFT == FETCH_PREFIX
}

pub fn own_range(address: u32) -> bool {
    in_subnet(address)
        || in_zero_or_loopback(address)
        || address >> CLASS_SHIFT >= MULTICAST_CLASS
        || address == QUAD100
        || in_backend_names(address)
}

pub fn backend_host(address: u32, host_loopback: bool, has_tunnel: bool) -> Option<String> {
    if address == GATEWAY {
        return host_loopback.then(|| LOOPBACK_HOST.to_owned());
    }
    let tunnel_resolver = address == QUAD100 && has_tunnel;
    let unroutable =
        in_subnet(address) || address == BROADCAST || is_multicast(address) || in_zero_or_loopback(address);
    (!tunnel_resolver && !unroutable).then(|| dotted(address))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_dotted_quads() {
        assert_eq!(dotted(GUEST), "10.0.2.15");
        assert_eq!(dotted(BROADCAST), "255.255.255.255");
    }

    #[test]
    fn the_gateway_is_the_host_only_with_host_loopback() {
        assert_eq!(backend_host(GATEWAY, true, false).as_deref(), Some("127.0.0.1"));
        assert_eq!(backend_host(GATEWAY, false, false), None);
    }

    #[test]
    fn keeps_its_own_ranges_off_the_backend() {
        for address in [DNS, GUEST, BROADCAST, 0xe000_0001, 0x7f00_0001, 0x0000_0001] {
            assert_eq!(backend_host(address, true, false), None, "{address:x}");
        }
        assert_eq!(backend_host(0x0808_0808, false, false).as_deref(), Some("8.8.8.8"));
    }

    #[test]
    fn the_tunnel_resolver_address_is_answered_here_only_with_a_tunnel() {
        assert_eq!(backend_host(QUAD100, false, true), None);
        assert_eq!(backend_host(QUAD100, false, false).as_deref(), Some("100.100.100.100"));
    }

    #[test]
    fn own_range_covers_backend_name_ranges_and_multicast_and_above() {
        assert!(own_range(0xc612_0001));
        assert!(own_range(0xc633_6405));
        assert!(own_range(0xf000_0000));
        assert!(!own_range(0xc633_6505));
        assert!(!own_range(0x0808_0808));
    }
}
