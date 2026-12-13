use crate::addr::{GATEWAY_MAC, GUEST, MAC_LEN, in_subnet};
use crate::core::Core;
use crate::env::Env;
use crate::flow::Flow;
use crate::proto::{ETH_SOURCE, ETH_TYPE, ETHER_ARP, ETHER_IPV4};
use crate::wire::{array_at, be16, be32, put, put16, put32};

const REQUEST_MIN_LENGTH: usize = 42;
const OPERATION: usize = 20;
const SENDER_MAC: usize = 22;
const SENDER_IP: usize = 28;
const TARGET_MAC: usize = 32;
const TARGET_IP: usize = 38;
const HARDWARE: usize = 14;
const PROTOCOL: usize = 16;
const SIZES: usize = 18;
const ETHERNET: u16 = 1;
const OP_REQUEST: u16 = 1;
const OP_REPLY: u16 = 2;
const IPV4_ADDRESS_SIZE: u8 = 4;
const MAC_SIZE: u8 = 6;

pub fn input(core: &Core, env: &mut impl Env, frame: &[u8]) -> Flow {
    if frame.len() < REQUEST_MIN_LENGTH || be16(frame, OPERATION)? != OP_REQUEST {
        return Ok(());
    }
    let target = be32(frame, TARGET_IP)?;
    let sender = be32(frame, SENDER_IP)?;
    if target == sender || target == GUEST || !in_subnet(target) {
        return Ok(());
    }
    let sender_mac = array_at::<MAC_LEN>(frame, SENDER_MAC);
    core.learn_guest_mac(sender_mac);
    let mut reply = vec![0; REQUEST_MIN_LENGTH];
    put(&mut reply, 0, &sender_mac);
    put(&mut reply, ETH_SOURCE, &GATEWAY_MAC);
    put16(&mut reply, ETH_TYPE, ETHER_ARP);
    put16(&mut reply, HARDWARE, ETHERNET);
    put16(&mut reply, PROTOCOL, ETHER_IPV4);
    put(&mut reply, SIZES, &[MAC_SIZE, IPV4_ADDRESS_SIZE]);
    put16(&mut reply, OPERATION, OP_REPLY);
    put(&mut reply, SENDER_MAC, &GATEWAY_MAC);
    put32(&mut reply, SENDER_IP, target);
    put(&mut reply, TARGET_MAC, &sender_mac);
    put32(&mut reply, TARGET_IP, sender);
    core.emit(env, reply)
}
