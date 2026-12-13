pub const GATEWAY_MAC: [u8; 6] = [0x52, 0x55, 0x0a, 0x00, 0x02, 0x02];
pub const GUEST_MAC: [u8; 6] = [0x52, 0x54, 0x00, 0x12, 0x34, 0x56];
pub const GUEST: u32 = 0x0a00_020f;
pub const GATEWAY: u32 = 0x0a00_0202;
pub const DNS: u32 = 0x0a00_0203;
pub const REMOTE: u32 = 0x5db8_d822;
pub const FIN: u8 = 1;
pub const SYN: u8 = 2;
pub const RST: u8 = 4;
pub const ACK: u8 = 16;

pub fn checksum(bytes: &[u8], seed: u32) -> u16 {
    let mut sum = seed;
    for pair in bytes.chunks(2) {
        sum += u32::from(pair[0]) << 8 | u32::from(pair.get(1).copied().unwrap_or(0));
    }
    while sum > 0xffff {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !(sum as u16)
}

pub fn ethernet(kind: u16, payload: &[u8]) -> Vec<u8> {
    [&GATEWAY_MAC[..], &GUEST_MAC[..], &kind.to_be_bytes()[..], payload].concat()
}

pub fn ip_packet(protocol: u8, source: u32, destination: u32, payload: &[u8]) -> Vec<u8> {
    let mut header = vec![0x45, 0, 0, 0, 0, 1, 0x40, 0, 64, protocol, 0, 0];
    header.extend(source.to_be_bytes());
    header.extend(destination.to_be_bytes());
    let total = u16::try_from(header.len() + payload.len()).unwrap();
    header[2..4].copy_from_slice(&total.to_be_bytes());
    let sum = checksum(&header, 0);
    header[10..12].copy_from_slice(&sum.to_be_bytes());
    [header, payload.to_vec()].concat()
}

pub fn udp_frame(destination: u32, source_port: u16, destination_port: u16, payload: &[u8]) -> Vec<u8> {
    let length = u16::try_from(8 + payload.len()).unwrap();
    let mut datagram =
        [&source_port.to_be_bytes()[..], &destination_port.to_be_bytes(), &length.to_be_bytes(), &[0, 0]]
            .concat();
    datagram.extend(payload);
    ethernet(0x0800, &ip_packet(17, GUEST, destination, &datagram))
}

#[derive(Debug)]
pub struct Segment<'a> {
    pub source_port: u16,
    pub destination_port: u16,
    pub seq: u32,
    pub ack: u32,
    pub flags: u8,
    pub window: u16,
    pub options: &'a [u8],
    pub payload: &'a [u8],
}

pub fn tcp_frame(destination: u32, segment: &Segment<'_>) -> Vec<u8> {
    let words = u8::try_from(5 + segment.options.len() / 4).unwrap();
    let mut bytes =
        [&segment.source_port.to_be_bytes()[..], &segment.destination_port.to_be_bytes()].concat();
    bytes.extend(segment.seq.to_be_bytes());
    bytes.extend(segment.ack.to_be_bytes());
    bytes.extend([words << 4, segment.flags]);
    bytes.extend(segment.window.to_be_bytes());
    bytes.extend([0, 0, 0, 0]);
    bytes.extend(segment.options);
    bytes.extend(segment.payload);
    ethernet(0x0800, &ip_packet(6, GUEST, destination, &bytes))
}

pub fn icmp_echo(destination: u32, payload: &[u8]) -> Vec<u8> {
    let mut message = vec![8, 0, 0, 0, 0, 7, 0, 1];
    message.extend(payload);
    let sum = checksum(&message, 0);
    message[2..4].copy_from_slice(&sum.to_be_bytes());
    ethernet(0x0800, &ip_packet(1, GUEST, destination, &message))
}

pub fn arp_request(target: u32) -> Vec<u8> {
    let mut body = vec![0, 1, 8, 0, 6, 4, 0, 1];
    body.extend(GUEST_MAC);
    body.extend(GUEST.to_be_bytes());
    body.extend([0; 6]);
    body.extend(target.to_be_bytes());
    ethernet(0x0806, &body)
}

pub fn dns_query(name: &str, kind: u16) -> Vec<u8> {
    let mut message = vec![0x12, 0x34, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for label in name.split('.') {
        message.push(u8::try_from(label.len()).unwrap());
        message.extend(label.as_bytes());
    }
    message.extend([0]);
    message.extend(kind.to_be_bytes());
    message.extend([0, 1]);
    message
}

#[derive(Debug)]
pub struct Parsed {
    pub protocol: u8,
    pub source: u32,
    pub destination: u32,
    pub l4: Vec<u8>,
    pub header_valid: bool,
}

pub fn parse(frame: &[u8]) -> Parsed {
    let total = usize::from(u16::from_be_bytes([frame[16], frame[17]]));
    Parsed {
        protocol: frame[23],
        source: u32::from_be_bytes(frame[26..30].try_into().unwrap()),
        destination: u32::from_be_bytes(frame[30..34].try_into().unwrap()),
        l4: frame[34..14 + total].to_vec(),
        header_valid: checksum(&frame[14..34], 0) == 0,
    }
}

pub fn l4_checksum_valid(parsed: &Parsed) -> bool {
    let length = u32::try_from(parsed.l4.len()).unwrap();
    let words = |address: u32| (address >> 16) + (address & 0xffff);
    let seed = words(parsed.source) + words(parsed.destination) + u32::from(parsed.protocol) + length;
    checksum(&parsed.l4, seed) == 0
}

pub fn tcp_fields(parsed: &Parsed) -> (u32, u32, u8, Vec<u8>) {
    let seq = u32::from_be_bytes(parsed.l4[4..8].try_into().unwrap());
    let ack = u32::from_be_bytes(parsed.l4[8..12].try_into().unwrap());
    let offset = usize::from(parsed.l4[12] >> 4) * 4;
    (seq, ack, parsed.l4[13], parsed.l4[offset..].to_vec())
}
