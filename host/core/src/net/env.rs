use std::collections::VecDeque;

use device_kit::Host;
use device_net_stack::driver::Driver;
use device_net_stack::{
    Backend, ConnId, Egress, Flow, FlowId, Resolver, Runtime, Stop, TimerId, Token, Tunnel, TunnelName,
};

use super::platform::NetPlatform;
use super::timers::Timers;

const QUEUE_FULL_TEXT: &str = "[net] the receive queue is full: network frames are dropped";

pub struct NetEnv<'a, P, H> {
    pub platform: &'a mut P,
    pub host: &'a mut H,
    pub driver: &'a Driver,
    pub timers: &'a mut Timers,
    pub deferred: &'a mut VecDeque<Token>,
}

fn whole_milliseconds(now: f64) -> u64 {
    device_kit::number::exact_u64(now.floor()).unwrap_or_default()
}

impl<P: NetPlatform, H: Host> NetEnv<'_, P, H> {
    fn now(&mut self) -> u64 {
        whole_milliseconds(self.platform.now_ms())
    }
}

impl<P: NetPlatform, H: Host> Runtime for NetEnv<'_, P, H> {
    fn now_ms(&mut self) -> Flow<f64> {
        Ok(self.platform.now_ms())
    }

    fn random(&mut self) -> Flow<f64> {
        self.platform.random().ok_or(Stop::ImportFailed)
    }

    fn emit(&mut self, frame: Vec<u8>) -> Flow {
        self.driver.enqueue(self.host, frame);
        if self.driver.take_drop_report() {
            self.platform.log(QUEUE_FULL_TEXT);
        }
        Ok(())
    }

    fn log(&mut self, message: &str) -> Flow {
        self.platform.log(message);
        Ok(())
    }

    fn timer_arm(&mut self, timer: TimerId, delay_ms: u32) -> Flow {
        let now = self.now();
        self.timers.arm(timer, u64::from(delay_ms), None, now);
        Ok(())
    }

    fn timer_arm_repeating(&mut self, timer: TimerId, period_ms: u32) -> Flow {
        let now = self.now();
        let period = u64::from(period_ms);
        self.timers.arm(timer, period, Some(period), now);
        Ok(())
    }

    fn timer_clear(&mut self, timer: TimerId) -> Flow {
        self.timers.clear(timer);
        Ok(())
    }

    fn defer(&mut self, token: Token) -> Flow {
        self.deferred.push_back(token);
        Ok(())
    }
}

impl<P: NetPlatform, H: Host> Backend for NetEnv<'_, P, H> {
    fn tcp_connect(&mut self, conn: ConnId, host: &str, port: u16) -> Flow {
        self.platform.tcp_connect(conn, host, port);
        Ok(())
    }

    fn tcp_write(&mut self, conn: ConnId, data: &[u8]) -> Flow {
        self.platform.tcp_write(conn, data);
        Ok(())
    }

    fn tcp_end(&mut self, conn: ConnId) -> Flow {
        self.platform.tcp_end(conn);
        Ok(())
    }

    fn tcp_destroy(&mut self, conn: ConnId) -> Flow {
        self.platform.tcp_destroy(conn);
        Ok(())
    }

    fn tcp_pause(&mut self, conn: ConnId) -> Flow {
        self.platform.tcp_pause(conn);
        Ok(())
    }

    fn tcp_resume(&mut self, conn: ConnId) -> Flow {
        self.platform.tcp_resume(conn);
        Ok(())
    }

    fn tcp_buffered(&mut self, conn: ConnId) -> Flow<u32> {
        Ok(self.platform.tcp_buffered(conn))
    }

    fn udp_supported(&mut self) -> Flow<bool> {
        Ok(true)
    }

    fn udp_open(&mut self, flow: FlowId, host: &str, port: u16) -> Flow {
        self.platform.udp_open(flow, host, port);
        Ok(())
    }

    fn udp_send(&mut self, flow: FlowId, data: &[u8]) -> Flow {
        self.platform.udp_send(flow, data);
        Ok(())
    }

    fn udp_close(&mut self, flow: FlowId) -> Flow {
        self.platform.udp_close(flow);
        Ok(())
    }

    fn lookup(&mut self, token: Token, name: &str) -> Flow {
        self.platform.lookup(token, name);
        Ok(())
    }

    fn ping_supported(&mut self) -> Flow<bool> {
        Ok(false)
    }

    fn ping(&mut self, _token: Token, _host: &str) -> Flow {
        Ok(())
    }
}

impl<P: NetPlatform, H: Host> Tunnel for NetEnv<'_, P, H> {
    fn tunnel_ipv4(&mut self) -> Flow<u32> {
        Ok(0)
    }

    fn tunnel_guest_address(&mut self) -> Flow<u32> {
        Ok(0)
    }

    fn tunnel_mtu(&mut self) -> Flow<u32> {
        Ok(0)
    }

    fn tunnel_routes(&mut self, _destination: u32) -> Flow<bool> {
        Ok(false)
    }

    fn tunnel_guest_reset(&mut self) -> Flow {
        Ok(())
    }

    fn tunnel_resolve(&mut self, _name: &str) -> Flow<TunnelName> {
        Ok(TunnelName::Undefined)
    }

    fn tunnel_exit_dns(&mut self) -> Flow<Option<Vec<Resolver>>> {
        Ok(None)
    }

    fn tunnel_send(&mut self, _packet: &[u8]) -> Flow<bool> {
        Ok(false)
    }

    fn tunnel_egress(&mut self, _packet: &[u8], _tunnel_address: u32, _mtu: u32) -> Flow<Egress> {
        Ok(Egress::Dropped)
    }

    fn tunnel_note(&mut self, _packet: &[u8]) -> Flow {
        Ok(())
    }

    fn tunnel_ingress(
        &mut self,
        _packet: &mut [u8],
        _tunnel_address: u32,
        _guest: u32,
        _mtu: u32,
    ) -> Flow<bool> {
        Ok(false)
    }

    fn tunnel_pass(&mut self, _packet: &mut [u8], _tunnel_address: u32, _mtu: u32) -> Flow<bool> {
        Ok(false)
    }

    fn tunnel_rewritten(&mut self, _packet: &[u8]) -> Flow<bool> {
        Ok(false)
    }
}
