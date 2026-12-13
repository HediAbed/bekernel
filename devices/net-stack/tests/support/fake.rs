use device_net_stack::{
    Backend, ConnId, Egress, Flow, FlowId, Resolver, Runtime, Stop, TimerId, Token, Tunnel, TunnelName,
};

#[derive(Debug, Clone, PartialEq)]
pub enum Call {
    Connect(ConnId, String, u16),
    Write(ConnId, Vec<u8>),
    End(ConnId),
    Destroy(ConnId),
    Pause(ConnId),
    Resume(ConnId),
    UdpOpen(FlowId, String, u16),
    UdpSend(FlowId, Vec<u8>),
    UdpClose(FlowId),
    Lookup(Token, String),
    Ping(Token, String),
    Arm(TimerId, u32),
    ArmRepeating(TimerId, u32),
    Clear(TimerId),
    Defer(Token),
    Log(String),
    GuestReset,
    Resolve(String),
}

pub type Hook = Box<dyn FnOnce(&mut Fake) -> Flow>;

#[derive(Default)]
pub struct Fake {
    pub frames: Vec<Vec<u8>>,
    pub calls: Vec<Call>,
    pub now: f64,
    pub udp: bool,
    pub ping: bool,
    pub buffered: u32,
    pub tunnel: TunnelFake,
    pub failing: Vec<&'static str>,
    pub hooks: Vec<(&'static str, Option<Hook>)>,
}

#[derive(Debug, Default)]
pub struct TunnelFake {
    pub address: u32,
    pub guest_address: u32,
    pub routed: bool,
    pub accepts: bool,
    pub name: Option<TunnelName>,
    pub exit: Option<Vec<Resolver>>,
    pub egress: Option<Egress>,
    pub sent: Vec<Vec<u8>>,
    pub noted: u32,
}

const TUNNEL_MTU: u32 = 1280;

impl Fake {
    pub fn with_udp() -> Self {
        Self { udp: true, ..Self::default() }
    }

    pub fn calls_of(&self, keep: impl Fn(&Call) -> bool) -> Vec<Call> {
        self.calls.iter().filter(|call| keep(call)).cloned().collect()
    }

    pub fn take_frames(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.frames)
    }

    pub fn fail_on(&mut self, import: &'static str) {
        self.failing.push(import);
    }

    pub fn after(&mut self, import: &'static str, hook: impl FnOnce(&mut Fake) -> Flow + 'static) {
        self.hooks.push((import, Some(Box::new(hook))));
    }

    fn reached(&mut self, import: &'static str) -> Flow {
        if self.failing.contains(&import) {
            return Err(Stop::ImportFailed);
        }
        let position = self.hooks.iter().position(|(name, hook)| *name == import && hook.is_some());
        let hook = position.and_then(|at| self.hooks[at].1.take());
        hook.map_or(Ok(()), |hook| hook(self))
    }
}

impl Runtime for Fake {
    fn now_ms(&mut self) -> Flow<f64> {
        self.reached("now")?;
        Ok(self.now)
    }

    fn random(&mut self) -> Flow<f64> {
        self.reached("random")?;
        Ok(0.5)
    }

    fn emit(&mut self, frame: Vec<u8>) -> Flow {
        self.frames.push(frame);
        self.reached("emit")
    }

    fn log(&mut self, message: &str) -> Flow {
        self.calls.push(Call::Log(message.to_owned()));
        self.reached("log")
    }

    fn timer_arm(&mut self, timer: TimerId, delay_ms: u32) -> Flow {
        self.calls.push(Call::Arm(timer, delay_ms));
        self.reached("timer_arm")
    }

    fn timer_arm_repeating(&mut self, timer: TimerId, period_ms: u32) -> Flow {
        self.calls.push(Call::ArmRepeating(timer, period_ms));
        self.reached("timer_arm_repeating")
    }

    fn timer_clear(&mut self, timer: TimerId) -> Flow {
        self.calls.push(Call::Clear(timer));
        self.reached("timer_clear")
    }

    fn defer(&mut self, token: Token) -> Flow {
        self.calls.push(Call::Defer(token));
        self.reached("defer")
    }
}

impl Backend for Fake {
    fn tcp_connect(&mut self, conn: ConnId, host: &str, port: u16) -> Flow {
        self.calls.push(Call::Connect(conn, host.to_owned(), port));
        self.reached("tcp_connect")
    }

    fn tcp_write(&mut self, conn: ConnId, data: &[u8]) -> Flow {
        self.calls.push(Call::Write(conn, data.to_vec()));
        self.reached("tcp_write")
    }

    fn tcp_end(&mut self, conn: ConnId) -> Flow {
        self.calls.push(Call::End(conn));
        self.reached("tcp_end")
    }

    fn tcp_destroy(&mut self, conn: ConnId) -> Flow {
        self.calls.push(Call::Destroy(conn));
        self.reached("tcp_destroy")
    }

    fn tcp_pause(&mut self, conn: ConnId) -> Flow {
        self.calls.push(Call::Pause(conn));
        self.reached("tcp_pause")
    }

    fn tcp_resume(&mut self, conn: ConnId) -> Flow {
        self.calls.push(Call::Resume(conn));
        self.reached("tcp_resume")
    }

    fn tcp_buffered(&mut self, _conn: ConnId) -> Flow<u32> {
        self.reached("tcp_buffered")?;
        Ok(self.buffered)
    }

    fn udp_supported(&mut self) -> Flow<bool> {
        self.reached("udp_supported")?;
        Ok(self.udp)
    }

    fn udp_open(&mut self, flow: FlowId, host: &str, port: u16) -> Flow {
        self.calls.push(Call::UdpOpen(flow, host.to_owned(), port));
        self.reached("udp_open")
    }

    fn udp_send(&mut self, flow: FlowId, data: &[u8]) -> Flow {
        self.calls.push(Call::UdpSend(flow, data.to_vec()));
        self.reached("udp_send")
    }

    fn udp_close(&mut self, flow: FlowId) -> Flow {
        self.calls.push(Call::UdpClose(flow));
        self.reached("udp_close")
    }

    fn lookup(&mut self, token: Token, name: &str) -> Flow {
        self.calls.push(Call::Lookup(token, name.to_owned()));
        self.reached("lookup")
    }

    fn ping_supported(&mut self) -> Flow<bool> {
        self.reached("ping_supported")?;
        Ok(self.ping)
    }

    fn ping(&mut self, token: Token, host: &str) -> Flow {
        self.calls.push(Call::Ping(token, host.to_owned()));
        self.reached("ping")
    }
}

impl Tunnel for Fake {
    fn tunnel_ipv4(&mut self) -> Flow<u32> {
        self.reached("tunnel_ipv4")?;
        Ok(self.tunnel.address)
    }

    fn tunnel_guest_address(&mut self) -> Flow<u32> {
        self.reached("tunnel_guest_address")?;
        Ok(self.tunnel.guest_address)
    }

    fn tunnel_mtu(&mut self) -> Flow<u32> {
        self.reached("tunnel_mtu")?;
        Ok(TUNNEL_MTU)
    }

    fn tunnel_routes(&mut self, _destination: u32) -> Flow<bool> {
        self.reached("tunnel_routes")?;
        Ok(self.tunnel.routed)
    }

    fn tunnel_guest_reset(&mut self) -> Flow {
        self.calls.push(Call::GuestReset);
        self.reached("tunnel_guest_reset")
    }

    fn tunnel_resolve(&mut self, name: &str) -> Flow<TunnelName> {
        self.calls.push(Call::Resolve(name.to_owned()));
        self.reached("tunnel_resolve")?;
        Ok(self.tunnel.name.clone().unwrap_or(TunnelName::Undefined))
    }

    fn tunnel_exit_dns(&mut self) -> Flow<Option<Vec<Resolver>>> {
        self.reached("tunnel_exit_dns")?;
        Ok(self.tunnel.exit.clone())
    }

    fn tunnel_send(&mut self, packet: &[u8]) -> Flow<bool> {
        self.tunnel.sent.push(packet.to_vec());
        self.reached("tunnel_send")?;
        Ok(self.tunnel.accepts)
    }

    fn tunnel_egress(&mut self, _packet: &[u8], _tunnel_address: u32, _mtu: u32) -> Flow<Egress> {
        self.reached("tunnel_egress")?;
        Ok(self.tunnel.egress.clone().unwrap_or(Egress::Dropped))
    }

    fn tunnel_note(&mut self, _packet: &[u8]) -> Flow {
        self.tunnel.noted += 1;
        self.reached("tunnel_note")
    }

    fn tunnel_ingress(
        &mut self,
        _packet: &mut [u8],
        _tunnel_address: u32,
        _guest: u32,
        _mtu: u32,
    ) -> Flow<bool> {
        self.reached("tunnel_ingress")?;
        Ok(self.tunnel.accepts)
    }

    fn tunnel_pass(&mut self, _packet: &mut [u8], _tunnel_address: u32, _mtu: u32) -> Flow<bool> {
        self.reached("tunnel_pass")?;
        Ok(self.tunnel.accepts)
    }

    fn tunnel_rewritten(&mut self, _packet: &[u8]) -> Flow<bool> {
        self.reached("tunnel_rewritten")?;
        Ok(false)
    }
}
