use std::collections::VecDeque;

use device_kit::Host;
use device_net_stack::driver::Driver;
use device_net_stack::{Config, Flow, SEND_QUEUE_LIMIT, Stack, Token};

use super::env::NetEnv;
use super::event::NetEvent;
use super::platform::NetPlatform;
use super::timers::Timers;

pub const MAC: [u8; 6] = [0x52, 0x54, 0x00, 0x12, 0x34, 0x56];
const INITIALISED: i64 = 0;
const EVENT_FAILED: &str = "[net] event failed: ";

#[derive(Debug)]
pub struct NetDevice<P> {
    stack: Stack,
    driver: Driver,
    platform: P,
    timers: Timers,
    deferred: VecDeque<Token>,
}

fn whole_milliseconds(now: f64) -> u64 {
    device_kit::number::exact_u64(now.floor()).unwrap_or_default()
}

impl<P: NetPlatform> NetDevice<P> {
    #[must_use]
    pub fn new(platform: P) -> Self {
        let config = Config { host_loopback: false, mtu: None, has_tunnel: false };
        Self {
            stack: Stack::new(config, MAC),
            driver: Driver::default(),
            platform,
            timers: Timers::default(),
            deferred: VecDeque::new(),
        }
    }

    pub fn with_platform<R>(&mut self, host: &mut impl Host, action: impl FnOnce(&mut P) -> R) -> R {
        let outcome = action(&mut self.platform);
        self.settle(host);
        outcome
    }

    fn with_env<H: Host, T>(
        &mut self,
        host: &mut H,
        action: impl FnOnce(&Stack, &mut NetEnv<'_, P, H>) -> Flow<T>,
    ) -> Option<T> {
        let mut env = NetEnv {
            platform: &mut self.platform,
            host,
            driver: &self.driver,
            timers: &mut self.timers,
            deferred: &mut self.deferred,
        };
        match action(&self.stack, &mut env) {
            Ok(value) => Some(value),
            Err(stop) => {
                self.platform.log(&format!("{EVENT_FAILED}{stop}"));
                None
            }
        }
    }

    pub fn init(&mut self, host: &mut impl Host, address: u64) -> i64 {
        let status = self.driver.init(host, address, &MAC);
        if status == INITIALISED {
            self.driver.set_linked(true);
        }
        status
    }

    pub fn send(&mut self, host: &mut impl Host, address: u64, length: i64) -> i64 {
        let accepted = self.driver.accept(host, address, length);
        let frame = match accepted {
            Ok(frame) => frame,
            Err(refused) => return refused.errno(),
        };
        let mut env = NetEnv {
            platform: &mut self.platform,
            host,
            driver: &self.driver,
            timers: &mut self.timers,
            deferred: &mut self.deferred,
        };
        self.driver.process(&self.stack, &mut env, frame);
        self.settle(host);
        length
    }

    #[must_use]
    pub fn rx_len(&self) -> i64 {
        self.driver.rx_len()
    }

    pub fn recv(&mut self, host: &mut impl Host, address: u64, max: i64) -> i64 {
        self.driver.recv(host, address, max)
    }

    pub fn handle(&mut self, host: &mut impl Host, event: NetEvent) {
        self.dispatch(host, event);
        self.settle(host);
    }

    fn dispatch(&mut self, host: &mut impl Host, event: NetEvent) {
        match event {
            NetEvent::TcpConnected(id) => self.with_env(host, |stack, env| stack.tcp_connected(env, id)),
            NetEvent::TcpData(id, data) => self.tcp_data(host, id, &data),
            NetEvent::TcpRemoteEnd(id) => self.with_env(host, |stack, env| stack.tcp_remote_end(env, id)),
            NetEvent::TcpDrained(id) => self.with_env(host, |stack, env| stack.tcp_drained(env, id)),
            NetEvent::TcpClosed(id, error) => {
                self.with_env(host, |stack, env| stack.tcp_closed(env, id, error.as_deref()))
            }
            NetEvent::UdpMessage(id, data) => {
                self.with_env(host, |stack, env| stack.udp_message(env, id, &data))
            }
            NetEvent::UdpClosed(id, cause) => {
                self.with_env(host, |stack, env| stack.udp_closed(env, id, &cause))
            }
            NetEvent::LookupDone(token, result) => {
                self.with_env(host, |stack, env| stack.lookup_done(env, token, &result))
            }
        };
    }

    fn tcp_data(&mut self, host: &mut impl Host, id: u32, data: &[u8]) -> Option<()> {
        if data.len() > SEND_QUEUE_LIMIT {
            return self.with_env(host, |stack, env| stack.tcp_overflow(env, id));
        }
        self.with_env(host, |stack, env| stack.tcp_data(env, id, data))
    }

    pub fn poll_timers(&mut self, host: &mut impl Host) {
        let now = self.platform.now_ms();
        for timer in self.timers.take_due(whole_milliseconds(now)) {
            self.with_env(host, |stack, env| stack.timer_fired(env, timer));
        }
        self.platform.expire(now);
        self.settle(host);
    }

    fn settle(&mut self, host: &mut impl Host) {
        loop {
            let events = self.platform.take_events();
            if events.is_empty() && self.deferred.is_empty() {
                return;
            }
            for event in events {
                self.dispatch(host, event);
            }
            while let Some(token) = self.deferred.pop_front() {
                self.with_env(host, |stack, env| stack.deferred(env, token));
            }
        }
    }

    #[must_use]
    pub fn next_timer_in(&mut self) -> Option<u64> {
        let now = self.platform.now_ms();
        let timer = self.timers.next_in(whole_milliseconds(now));
        [timer, self.platform.next_deadline_in(now)].into_iter().flatten().min()
    }

    pub fn close(&mut self, host: &mut impl Host) {
        self.with_env(host, |stack, env| stack.close(env));
        self.platform.destroy_sockets();
        self.settle(host);
    }
}
