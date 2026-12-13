pub const ETH_HEADER: usize = 14;
pub const ETH_TYPE: usize = 12;
pub const ETH_SOURCE: usize = 6;
pub const ETHER_ARP: u16 = 0x0806;
pub const ETHER_IPV4: u16 = 0x0800;

pub const IP_VERSION: usize = 14;
pub const IP_TOTAL: usize = 16;
pub const IP_ID: usize = 18;
pub const IP_FRAGMENT: usize = 20;
pub const IP_TTL: usize = 22;
pub const IP_PROTOCOL: usize = 23;
pub const IP_CHECKSUM: usize = 24;
pub const IP_SOURCE: usize = 26;
pub const IP_DESTINATION: usize = 30;
pub const IP_END: usize = 34;
pub const IP_HEADER: usize = 20;
pub const IP_VERSION_HEADER: u8 = 0x45;
pub const IP_VERSION_SHIFT: u8 = 4;
pub const IP_HEADER_WORDS_MASK: u8 = 15;
pub const IP_WORD: usize = 4;
pub const DONT_FRAGMENT: u16 = 0x4000;
pub const FRAGMENT_MASK: u16 = 0x3fff;
pub const DEFAULT_TTL: u8 = 64;
pub const IPV4: u8 = 4;

pub const PROTO_ICMP: u8 = 1;
pub const PROTO_TCP: u8 = 6;
pub const PROTO_UDP: u8 = 17;

pub const TCP_SPORT: usize = 0;
pub const TCP_DPORT: usize = 2;
pub const TCP_SEQ: usize = 4;
pub const TCP_ACK: usize = 8;
pub const TCP_OFFSET: usize = 12;
pub const TCP_FLAGS: usize = 13;
pub const TCP_WINDOW: usize = 14;
pub const TCP_HEADER: usize = 20;
pub const TCP_OFFSET_SHIFT: u8 = 4;
pub const TCP_OFFSET_UNIT: usize = 4;
pub const TCP_OPTIONS_FROM: usize = 20;

pub const FRAME_TCP_SPORT: usize = 34;
pub const FRAME_TCP_DPORT: usize = 36;
pub const FRAME_TCP_SEQ: usize = 38;
pub const FRAME_TCP_ACK: usize = 42;
pub const FRAME_TCP_OFFSET: usize = 46;
pub const FRAME_TCP_WINDOW: usize = 48;
pub const FRAME_TCP_CHECKSUM: usize = 50;
pub const FRAME_TCP_OPTIONS: usize = 54;

pub const UDP_SPORT: usize = 0;
pub const UDP_DPORT: usize = 2;
pub const UDP_LENGTH: usize = 4;
pub const UDP_HEADER: usize = 8;
pub const FRAME_UDP_SPORT: usize = 34;
pub const FRAME_UDP_DPORT: usize = 36;
pub const FRAME_UDP_LENGTH: usize = 38;
pub const FRAME_UDP_CHECKSUM: usize = 40;
pub const FRAME_UDP_PAYLOAD: usize = 42;

pub const ICMP_ECHO_REQUEST: u8 = 8;
pub const ICMP_ECHO_REPLY: u8 = 0;
pub const ICMP_UNREACHABLE: u8 = 3;
pub const ICMP_HEADER: usize = 8;
pub const FRAME_ICMP: usize = 34;
pub const FRAME_ICMP_CHECKSUM: usize = 36;
pub const FRAME_ICMP_MTU: usize = 40;
pub const ICMP_CODE_HOST: u8 = 1;
pub const ICMP_CODE_PORT: u8 = 3;
pub const ICMP_CODE_FRAGMENTATION: u8 = 4;
pub const ICMP_CODE_PROHIBITED: u8 = 13;

pub const FIN: u8 = 1;
pub const SYN: u8 = 2;
pub const RST: u8 = 4;
pub const PSH: u8 = 8;
pub const ACK: u8 = 16;

pub const QUOTE_L4_BYTES: usize = 8;
