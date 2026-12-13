use std::cell::RefCell;
use std::collections::HashMap;

use crate::addr::MAC_LEN;
use crate::arp;
use crate::core::{Config, Core, TimerOwner};
use crate::dns::{Dns, LookupResult};
use crate::env::{CloseCause, Env};
use crate::flow::Flow;
use crate::ids::{ConnId, FlowId, TimerId, Token};
use crate::proto::{ETH_HEADER, ETH_TYPE, ETHER_ARP, ETHER_IPV4};
use crate::tcp::TcpConn;
use crate::tcp_table::TcpTable;
use crate::udp::UdpTable;
use crate::wire::be16;

#[derive(Debug, Clone)]
pub struct Echo {
    pub message: Vec<u8>,
    pub source: u32,
    pub destination: u32,
}

#[derive(Debug)]
pub struct Stack {
    pub core: Core,
    pub tcp: TcpTable,
    pub udp: UdpTable,
    pub dns: Dns,
    pub(crate) pings: RefCell<HashMap<Token, Echo>>,
}

impl Stack {
    #[must_use]
    pub fn new(config: Config, mac: [u8; MAC_LEN]) -> Self {
        Self {
            core: Core::new(config, mac),
            tcp: TcpTable::default(),
            udp: UdpTable::default(),
            dns: Dns::default(),
            pings: RefCell::new(HashMap::new()),
        }
    }

    pub fn send(&self, env: &mut impl Env, frame: &[u8]) -> Flow {
        self.core.stats.rx.bump();
        if frame.len() < ETH_HEADER {
            return Ok(());
        }
        match be16(frame, ETH_TYPE)? {
            ETHER_ARP => arp::input(&self.core, env, frame),
            ETHER_IPV4 => self.ipv4(env, frame),
            _ => Ok(()),
        }
    }

    pub fn close(&self, env: &mut impl Env) -> Flow {
        self.dns.clear_forwards(&self.core, env)?;
        self.tcp.close_all(&self.core, env)?;
        self.udp.close_all(&self.core, env)
    }

    pub fn udp_expire(&self, env: &mut impl Env) -> Flow {
        self.udp.expire(&self.core, env)
    }

    pub fn timer_fired(&self, env: &mut impl Env, timer: TimerId) -> Flow {
        let Some(owner) = self.core.owner_of(timer) else {
            return Ok(());
        };
        match owner {
            TimerOwner::Tcp(id) => {
                self.core.expire(timer);
                self.tcp.dispatch(id, |conn| conn.on_timer(&self.core, env))
            }
            TimerOwner::UdpSweep => self.udp.expire(&self.core, env),
            TimerOwner::DnsForward(port) => {
                self.core.expire(timer);
                self.dns.timer_fired(&self.core, env, port)
            }
        }
    }

    fn conn_event<E: Env>(
        &self,
        env: &mut E,
        id: ConnId,
        event: impl FnOnce(&TcpConn, &Core, &mut E) -> Flow,
    ) -> Flow {
        self.tcp.dispatch(id, |conn| event(conn, &self.core, env))
    }

    pub fn tcp_connected(&self, env: &mut impl Env, id: ConnId) -> Flow {
        self.conn_event(env, id, TcpConn::on_connected)
    }

    pub fn tcp_data(&self, env: &mut impl Env, id: ConnId, data: &[u8]) -> Flow {
        self.conn_event(env, id, |conn, core, env| conn.on_data(core, env, data))
    }

    pub fn tcp_overflow(&self, env: &mut impl Env, id: ConnId) -> Flow {
        self.conn_event(env, id, TcpConn::on_overflow)
    }

    pub fn tcp_remote_end(&self, env: &mut impl Env, id: ConnId) -> Flow {
        self.conn_event(env, id, TcpConn::on_remote_end)
    }

    pub fn tcp_drained(&self, env: &mut impl Env, id: ConnId) -> Flow {
        self.conn_event(env, id, TcpConn::on_drained)
    }

    pub fn tcp_closed(&self, env: &mut impl Env, id: ConnId, error: Option<&str>) -> Flow {
        self.conn_event(env, id, |conn, core, env| conn.on_closed(core, env, error))
    }

    pub fn udp_message(&self, env: &mut impl Env, id: FlowId, data: &[u8]) -> Flow {
        self.udp.message(&self.core, env, id, data)
    }

    pub fn udp_closed(&self, env: &mut impl Env, id: FlowId, cause: &CloseCause) -> Flow {
        self.udp.closed(&self.core, env, id, cause)
    }

    pub fn lookup_done(&self, env: &mut impl Env, token: Token, result: &LookupResult) -> Flow {
        self.dns.lookup_done(&self.core, env, token, result)
    }

    pub fn deferred(&self, env: &mut impl Env, token: Token) -> Flow {
        self.dns.resumed(&self.core, env, token)
    }

    pub fn ping_done(&self, env: &mut impl Env, token: Token, answered: bool) -> Flow {
        let echo = self.pings.borrow_mut().remove(&token);
        self.core.release_token(token);
        match echo {
            Some(echo) if answered => self.core.echo_reply(env, &echo.message, echo.destination, echo.source),
            _ => Ok(()),
        }
    }

    pub fn pings_in_flight(&self) -> usize {
        self.pings.borrow().len()
    }
}
