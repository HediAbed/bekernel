use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

use crate::addr::MAC_LEN;
use crate::env::Env;
use crate::flow::Flow;
use crate::ids::{ConnId, TimerId, Token, next_unused};
use crate::stats::{Stats, TunnelStats};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Config {
    pub host_loopback: bool,
    pub mtu: Option<i32>,
    pub has_tunnel: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimerOwner {
    Tcp(ConnId),
    UdpSweep,
    DnsForward(u16),
}

#[derive(Debug)]
pub struct Core {
    pub config: Config,
    pub stats: Stats,
    pub tunnel_stats: TunnelStats,
    guest_mac: Cell<[u8; MAC_LEN]>,
    ip_id: Cell<u16>,
    timers: RefCell<HashMap<TimerId, TimerOwner>>,
    next_timer: Cell<TimerId>,
    live_tokens: RefCell<HashSet<Token>>,
    next_token: Cell<Token>,
}

impl Core {
    pub fn new(config: Config, mac: [u8; MAC_LEN]) -> Self {
        Self {
            config,
            stats: Stats::default(),
            tunnel_stats: TunnelStats::default(),
            guest_mac: Cell::new(mac),
            ip_id: Cell::new(1),
            timers: RefCell::new(HashMap::new()),
            next_timer: Cell::new(0),
            live_tokens: RefCell::new(HashSet::new()),
            next_token: Cell::new(0),
        }
    }

    pub fn guest_mac(&self) -> [u8; MAC_LEN] {
        self.guest_mac.get()
    }

    pub fn learn_guest_mac(&self, mac: [u8; MAC_LEN]) {
        self.guest_mac.set(mac);
    }

    pub fn ip_id(&self) -> u16 {
        self.ip_id.get()
    }

    pub fn next_ip_id(&self) -> u16 {
        let next = self.ip_id.get().wrapping_add(1);
        self.ip_id.set(next);
        next
    }

    pub fn token(&self) -> Token {
        let mut live = self.live_tokens.borrow_mut();
        let token = next_unused(&self.next_token, |id| live.contains(&id));
        live.insert(token);
        token
    }

    pub fn release_token(&self, token: Token) {
        self.live_tokens.borrow_mut().remove(&token);
    }

    pub fn arm(&self, env: &mut impl Env, owner: TimerOwner, delay_ms: u32) -> Flow<TimerId> {
        let timer = self.register(owner);
        env.timer_arm(timer, delay_ms).inspect_err(|_| self.expire(timer))?;
        Ok(timer)
    }

    pub fn arm_repeating(&self, env: &mut impl Env, owner: TimerOwner, period_ms: u32) -> Flow<TimerId> {
        let timer = self.register(owner);
        env.timer_arm_repeating(timer, period_ms).inspect_err(|_| self.expire(timer))?;
        Ok(timer)
    }

    fn register(&self, owner: TimerOwner) -> TimerId {
        let mut timers = self.timers.borrow_mut();
        let timer = next_unused(&self.next_timer, |id| timers.contains_key(&id));
        timers.insert(timer, owner);
        timer
    }

    pub fn disarm(&self, env: &mut impl Env, timer: TimerId) -> Flow {
        self.expire(timer);
        env.timer_clear(timer)
    }

    pub fn owner_of(&self, timer: TimerId) -> Option<TimerOwner> {
        self.timers.borrow().get(&timer).copied()
    }

    pub fn expire(&self, timer: TimerId) {
        self.timers.borrow_mut().remove(&timer);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAC: [u8; MAC_LEN] = [1, 2, 3, 4, 5, 6];
    const CONFIG: Config = Config { host_loopback: false, mtu: None, has_tunnel: false };

    #[test]
    fn a_wrapped_timer_id_never_replaces_a_live_owner() {
        let core = Core::new(CONFIG, MAC);
        let sweep = core.register(TimerOwner::UdpSweep);
        core.next_timer.set(sweep.wrapping_sub(1));
        let tcp = core.register(TimerOwner::Tcp(7));
        assert_ne!(tcp, sweep);
        assert_eq!(core.owner_of(sweep), Some(TimerOwner::UdpSweep));
        assert_eq!(core.owner_of(tcp), Some(TimerOwner::Tcp(7)));
    }

    #[test]
    fn a_wrapped_token_is_never_handed_out_while_it_is_live() {
        let core = Core::new(CONFIG, MAC);
        let first = core.token();
        core.next_token.set(first.wrapping_sub(1));
        let second = core.token();
        assert_ne!(first, second);
        core.release_token(first);
        core.next_token.set(first.wrapping_sub(1));
        assert_eq!(core.token(), first);
    }

    #[test]
    fn the_ip_identification_wraps_like_a_sixteen_bit_counter() {
        let core = Core::new(CONFIG, MAC);
        core.ip_id.set(u16::MAX);
        assert_eq!(core.next_ip_id(), 0);
        assert_eq!(core.next_ip_id(), 1);
    }
}
