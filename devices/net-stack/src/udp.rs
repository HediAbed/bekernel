use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use crate::addr::{GUEST, dotted};
use crate::core::{Core, TimerOwner};
use crate::env::{CloseCause, Env};
use crate::flow::Flow;
use crate::ids::{FlowId, TimerId, next_unused};
use crate::logs::PREFIX;
use crate::proto::{ICMP_CODE_PORT, IP_HEADER, UDP_HEADER};

pub const IDLE_MS: u32 = 60_000;
pub const MAX_FLOWS: usize = 256;
const MAX_IPV4_LENGTH: usize = 0xffff;
pub const MAX_PAYLOAD: usize = MAX_IPV4_LENGTH - IP_HEADER - UDP_HEADER;
const SWEEP_DIVISOR: u32 = 4;
const SWEEP_MS: u32 = IDLE_MS / SWEEP_DIVISOR;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct UdpKey {
    pub guest_port: u16,
    pub remote: u32,
    pub port: u16,
}

#[derive(Debug, Clone, Copy)]
pub struct Datagram<'a> {
    pub quote: &'a [u8],
    pub source_port: u16,
    pub destination: u32,
    pub destination_port: u16,
    pub host: &'a str,
    pub payload: &'a [u8],
}

#[derive(Debug)]
pub struct UdpFlow {
    id: FlowId,
    key: UdpKey,
    quote: RefCell<Vec<u8>>,
    last_active: Cell<f64>,
    stamp: Cell<u64>,
    closed: Cell<bool>,
    opened: Cell<bool>,
}

#[derive(Debug, Default)]
struct Slots {
    flows: HashMap<UdpKey, Rc<UdpFlow>>,
    order: BTreeMap<u64, UdpKey>,
    by_id: HashMap<FlowId, Rc<UdpFlow>>,
    stamp: u64,
}

#[derive(Debug, Default)]
pub struct UdpTable {
    slots: RefCell<Slots>,
    last_id: Cell<FlowId>,
    sweep: Cell<Option<TimerId>>,
    last_error: RefCell<Option<String>>,
}

impl UdpTable {
    pub fn len(&self) -> usize {
        self.slots.borrow().flows.len()
    }

    pub fn sweep_timer(&self) -> Option<TimerId> {
        self.sweep.get()
    }

    pub fn last_error(&self) -> Option<String> {
        self.last_error.borrow().clone()
    }

    pub fn listing(&self) -> Vec<(UdpKey, f64)> {
        let slots = self.slots.borrow();
        let flows = slots.order.values().filter_map(|key| slots.flows.get(key));
        flows.map(|flow| (flow.key, flow.last_active.get())).collect()
    }

    pub fn set_last_active(&self, key: UdpKey, value: f64) {
        if let Some(flow) = self.slots.borrow().flows.get(&key) {
            flow.last_active.set(value);
        }
    }

    fn in_order(&self) -> Vec<Rc<UdpFlow>> {
        let slots = self.slots.borrow();
        slots.order.values().filter_map(|key| slots.flows.get(key).cloned()).collect()
    }

    pub fn forward(&self, core: &Core, env: &mut impl Env, datagram: &Datagram<'_>) -> Flow {
        let key = UdpKey {
            guest_port: datagram.source_port,
            remote: datagram.destination,
            port: datagram.destination_port,
        };
        let existing = self.slots.borrow().flows.get(&key).cloned();
        let flow = match existing {
            Some(flow) => flow,
            None => match self.open(core, env, key, datagram)? {
                Some(flow) => flow,
                None => return Ok(()),
            },
        };
        *flow.quote.borrow_mut() = datagram.quote.to_vec();
        self.touch(env, &flow)?;
        env.udp_send(flow.id, datagram.payload)
    }

    fn open(
        &self,
        core: &Core,
        env: &mut impl Env,
        key: UdpKey,
        datagram: &Datagram<'_>,
    ) -> Flow<Option<Rc<UdpFlow>>> {
        if self.len() >= MAX_FLOWS
            && let Some(oldest) = self.in_order().first()
        {
            self.close(core, env, oldest)?;
        }
        let flow = self.register(key, datagram.quote);
        core.stats.udp_opened.bump();
        env.udp_open(flow.id, datagram.host, datagram.destination_port)
            .inspect_err(|_| self.forget(&flow))?;
        flow.opened.set(true);
        if flow.closed.get() {
            return Ok(None);
        }
        if self.sweep.get().is_none() {
            self.sweep.set(Some(core.arm_repeating(env, TimerOwner::UdpSweep, SWEEP_MS)?));
        }
        Ok(Some(flow))
    }

    fn register(&self, key: UdpKey, quote: &[u8]) -> Rc<UdpFlow> {
        let mut slots = self.slots.borrow_mut();
        let id = next_unused(&self.last_id, |candidate| slots.by_id.contains_key(&candidate));
        let flow = Rc::new(UdpFlow {
            id,
            key,
            quote: RefCell::new(quote.to_vec()),
            last_active: Cell::new(0.0),
            stamp: Cell::new(0),
            closed: Cell::new(false),
            opened: Cell::new(false),
        });
        slots.by_id.insert(id, Rc::clone(&flow));
        flow
    }

    fn forget(&self, flow: &UdpFlow) {
        self.slots.borrow_mut().by_id.remove(&flow.id);
    }

    fn touch(&self, env: &mut impl Env, flow: &Rc<UdpFlow>) -> Flow {
        {
            let mut slots = self.slots.borrow_mut();
            slots.order.remove(&flow.stamp.get());
            slots.stamp += 1;
            flow.stamp.set(slots.stamp);
            let stamp = slots.stamp;
            slots.order.insert(stamp, flow.key);
            slots.flows.insert(flow.key, Rc::clone(flow));
        }
        flow.last_active.set(env.now_ms()?);
        Ok(())
    }

    fn release_idle_sweep(&self, core: &Core, env: &mut impl Env) -> Flow {
        if !self.slots.borrow().flows.is_empty() {
            return Ok(());
        }
        match self.sweep.take() {
            Some(timer) => core.disarm(env, timer),
            None => Ok(()),
        }
    }

    fn close(&self, core: &Core, env: &mut impl Env, flow: &Rc<UdpFlow>) -> Flow {
        if flow.closed.replace(true) {
            return Ok(());
        }
        {
            let mut slots = self.slots.borrow_mut();
            if slots.flows.get(&flow.key).is_some_and(|held| Rc::ptr_eq(held, flow)) {
                slots.flows.remove(&flow.key);
                slots.order.remove(&flow.stamp.get());
            }
            slots.by_id.remove(&flow.id);
        }
        if flow.opened.get() {
            env.udp_close(flow.id)?;
        }
        self.release_idle_sweep(core, env)
    }

    pub fn close_all(&self, core: &Core, env: &mut impl Env) -> Flow {
        for flow in self.in_order() {
            self.close(core, env, &flow)?;
        }
        Ok(())
    }

    pub fn expire(&self, core: &Core, env: &mut impl Env) -> Flow {
        let oldest_allowed = env.now_ms()? - f64::from(IDLE_MS);
        loop {
            let stale =
                self.in_order().into_iter().next().filter(|flow| flow.last_active.get() < oldest_allowed);
            let Some(flow) = stale else {
                return Ok(());
            };
            self.close(core, env, &flow)?;
        }
    }

    fn live(&self, id: FlowId) -> Option<Rc<UdpFlow>> {
        self.slots.borrow().by_id.get(&id).filter(|flow| !flow.closed.get()).cloned()
    }

    pub fn message(&self, core: &Core, env: &mut impl Env, id: FlowId, data: &[u8]) -> Flow {
        let Some(flow) = self.live(id).filter(|_| data.len() <= MAX_PAYLOAD) else {
            return Ok(());
        };
        *self.last_error.borrow_mut() = None;
        self.touch(env, &flow)?;
        core.send_udp(env, (flow.key.remote, flow.key.port, GUEST, flow.key.guest_port), data, None)
    }

    pub fn closed(&self, core: &Core, env: &mut impl Env, id: FlowId, cause: &CloseCause) -> Flow {
        let Some(flow) = self.live(id) else {
            return Ok(());
        };
        self.close(core, env, &flow)?;
        let quote = flow.quote.borrow().clone();
        self.report(core, env, (&quote, flow.key), cause)
    }

    fn report(&self, core: &Core, env: &mut impl Env, flow: (&[u8], UdpKey), cause: &CloseCause) -> Flow {
        let (quote, key) = flow;
        match cause {
            CloseCause::Refused => core.icmp_unreachable(env, quote, (GUEST, key.remote), ICMP_CODE_PORT, 0),
            CloseCause::Failed(message) if self.last_error.borrow().as_ref() != Some(message) => {
                *self.last_error.borrow_mut() = Some(message.clone());
                env.log(&format!("{PREFIX} udp {}:{}: {message}", dotted(key.remote), key.port))
            }
            CloseCause::Failed(_) | CloseCause::Clean => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: UdpKey = UdpKey { guest_port: 6000, remote: 0x0a00_0001, port: 53 };
    const OTHER_KEY: UdpKey = UdpKey { guest_port: 6001, remote: 0x0a00_0001, port: 53 };

    #[test]
    fn a_wrapped_flow_id_never_replaces_a_live_flow() {
        let table = UdpTable::default();
        let live = table.register(KEY, &[]);
        table.last_id.set(live.id.wrapping_sub(1));
        let next = table.register(OTHER_KEY, &[]);
        assert_ne!(live.id, next.id);
        assert!(table.live(live.id).is_some_and(|held| Rc::ptr_eq(&held, &live)));
        assert!(table.live(next.id).is_some_and(|held| Rc::ptr_eq(&held, &next)));
    }
}
