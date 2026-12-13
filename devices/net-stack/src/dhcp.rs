use crate::addr::{BROADCAST, DNS, GATEWAY, GUEST, MAC_LEN, MASK, NETWORK};
use crate::core::Core;
use crate::env::Env;
use crate::flow::Flow;
use crate::wire::{array_at, be32, low_byte, put, put32, sub};

const MIN_LENGTH: usize = 240;
const OPTIONS_AT: usize = 240;
const MAGIC_AT: usize = 236;
const MAGIC: u32 = 0x6382_5363;
const BOOT_REQUEST: u8 = 1;
const BOOT_REPLY: u8 = 2;
const HARDWARE_ETHERNET: u8 = 1;
const HARDWARE_LENGTH: u8 = 6;
const XID: (usize, usize) = (4, 8);
const FLAGS: (usize, usize) = (10, 12);
const CIADDR: (usize, usize) = (12, 16);
const YIADDR: usize = 16;
const SIADDR: usize = 20;
const CHADDR: (usize, usize) = (28, 44);
const CHADDR_MAC: usize = 28;
const OP_PAD: u8 = 0;
const OP_END: u8 = 255;
const OP_MESSAGE_TYPE: u8 = 53;
const OP_SERVER: u8 = 54;
const OP_LEASE: u8 = 51;
const OP_MASK: u8 = 1;
const OP_ROUTER: u8 = 3;
const OP_DNS: u8 = 6;
const OP_BROADCAST: u8 = 28;
const OP_MTU: u8 = 26;
const LEASE_SECONDS: u32 = 86400;
const DISCOVER: u8 = 1;
const REQUEST: u8 = 3;
const INFORM: u8 = 8;
const OFFER: u8 = 2;
const ACKNOWLEDGE: u8 = 5;
const OPTION_HEADER: usize = 2;
const SERVER_PORT: u16 = 67;
const CLIENT_PORT: u16 = 68;
const MTU_SHIFT: u32 = 8;
const TYPE_AT: usize = 2;
const LENGTH_AT: usize = 1;

fn reply_type(request: Option<u8>) -> Option<u8> {
    match request {
        Some(DISCOVER) => Some(OFFER),
        Some(REQUEST | INFORM) => Some(ACKNOWLEDGE),
        _ => None,
    }
}

fn request_type(payload: &[u8]) -> Option<u8> {
    let mut message_type = Some(0);
    let mut at = OPTIONS_AT;
    while at < payload.len() && payload.get(at) != Some(&OP_END) {
        match payload.get(at) {
            Some(&OP_PAD) => {
                at += 1;
                continue;
            }
            Some(&OP_MESSAGE_TYPE) => message_type = payload.get(at + TYPE_AT).copied(),
            _ => {}
        }
        let Some(length) = payload.get(at + LENGTH_AT) else {
            break;
        };
        at += OPTION_HEADER + usize::from(*length);
    }
    message_type
}

fn option(code: u8, value: &[u8]) -> Vec<u8> {
    let length = u8::try_from(value.len()).unwrap_or_default();
    [&[code, length][..], value].concat()
}

fn options(reply: u8, request: u8, mtu: Option<i32>) -> Vec<u8> {
    let mut options = option(OP_MESSAGE_TYPE, &[reply]);
    options.extend(option(OP_SERVER, &GATEWAY.to_be_bytes()));
    if request != INFORM {
        options.extend(option(OP_LEASE, &LEASE_SECONDS.to_be_bytes()));
    }
    options.extend(option(OP_MASK, &MASK.to_be_bytes()));
    options.extend(option(OP_ROUTER, &GATEWAY.to_be_bytes()));
    options.extend(option(OP_DNS, &DNS.to_be_bytes()));
    options.extend(option(OP_BROADCAST, &(NETWORK | !MASK).to_be_bytes()));
    if let Some(mtu) = mtu {
        options.extend(option(OP_MTU, &[low_byte(mtu >> MTU_SHIFT), low_byte(mtu)]));
    }
    options.push(OP_END);
    options
}

fn copy_range(target: &mut [u8], request: &[u8], range: (usize, usize)) {
    put(target, range.0, sub(request, range.0, range.1));
}

fn reply_payload(request: &[u8], kind: u8, mtu: Option<i32>) -> Vec<u8> {
    let options = options(reply_type(Some(kind)).unwrap_or_default(), kind, mtu);
    let mut reply = vec![0; MIN_LENGTH + options.len()];
    put(&mut reply, 0, &[BOOT_REPLY, HARDWARE_ETHERNET, HARDWARE_LENGTH]);
    for range in [XID, FLAGS, CIADDR, CHADDR] {
        copy_range(&mut reply, request, range);
    }
    if kind != INFORM {
        put32(&mut reply, YIADDR, GUEST);
    }
    put32(&mut reply, SIADDR, GATEWAY);
    put32(&mut reply, MAGIC_AT, MAGIC);
    put(&mut reply, OPTIONS_AT, &options);
    reply
}

pub fn input(core: &Core, env: &mut impl Env, payload: &[u8]) -> Flow {
    if payload.len() < MIN_LENGTH
        || payload.first() != Some(&BOOT_REQUEST)
        || be32(payload, MAGIC_AT)? != MAGIC
    {
        return Ok(());
    }
    let kind = request_type(payload);
    let Some(reply) = reply_type(kind) else {
        return Ok(());
    };
    let kind = kind.unwrap_or_default();
    if kind == DISCOVER && core.config.has_tunnel {
        env.tunnel_guest_reset()?;
    }
    let reply_bytes = reply_payload(payload, kind, core.config.mtu);
    let chaddr = array_at::<MAC_LEN>(payload, CHADDR_MAC);
    core.send_broadcast_udp(env, (GATEWAY, SERVER_PORT, BROADCAST, CLIENT_PORT), &reply_bytes)?;
    if reply == ACKNOWLEDGE {
        core.learn_guest_mac(chaddr);
    }
    Ok(())
}
