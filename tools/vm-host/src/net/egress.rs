use std::io::{self, ErrorKind};
use std::net::{SocketAddr, ToSocketAddrs};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use egress_policy::{Interfaces, Policy, SystemInterfaces};

pub const MAX_SOCKET_THREADS: usize = 1024;

pub fn host_policy() -> io::Result<Policy> {
    let interfaces = Interfaces::from_source(&SystemInterfaces)?;
    Ok(Policy::strict().with_interfaces(interfaces))
}

#[derive(Debug, Clone)]
pub struct Egress {
    policy: Policy,
    live: Arc<AtomicUsize>,
    limit: usize,
}

struct Slot {
    live: Arc<AtomicUsize>,
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.live.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Egress {
    #[must_use]
    pub fn new(policy: Policy, limit: usize) -> Self {
        Self { policy, live: Arc::default(), limit }
    }

    pub fn resolve(&self, host: &str, port: u16) -> io::Result<SocketAddr> {
        self.policy.check_port(port).map_err(|denial| io::Error::new(ErrorKind::PermissionDenied, denial))?;
        let mut denied = None;
        for address in (host, port).to_socket_addrs()?.filter(SocketAddr::is_ipv4) {
            match self.policy.check_address(address.ip()) {
                Ok(()) => return Ok(address),
                Err(denial) => denied = Some(denial),
            }
        }
        Err(denied.map_or_else(
            || io::Error::new(ErrorKind::NotFound, format!("no IPv4 address for {host}")),
            |denial| io::Error::new(ErrorKind::PermissionDenied, denial),
        ))
    }

    pub fn spawn(&self, task: impl FnOnce() + Send + 'static) -> bool {
        let admitted = self
            .live
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |live| (live < self.limit).then_some(live + 1))
            .is_ok();
        if admitted {
            let slot = Slot { live: self.live.clone() };
            thread::spawn(move || {
                task();
                drop(slot);
            });
        }
        admitted
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use super::*;

    #[test]
    fn a_name_or_literal_that_resolves_to_a_private_or_loopback_address_is_refused() {
        let egress = Egress::new(Policy::strict(), MAX_SOCKET_THREADS);
        for host in ["127.0.0.1", "192.168.1.10", "10.1.2.3", "169.254.169.254", "100.64.0.1", "localhost"] {
            let error = egress.resolve(host, 80).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::PermissionDenied, "{host}");
        }
        assert!(egress.resolve("8.8.8.8", 80).is_ok());
    }

    #[test]
    fn mail_submission_is_refused_and_loopback_is_allowed_by_the_loopback_policy() {
        let egress = Egress::new(Policy::loopback_allowed(), MAX_SOCKET_THREADS);
        assert!(egress.resolve("127.0.0.1", 80).is_ok());
        assert_eq!(egress.resolve("127.0.0.1", 25).unwrap_err().kind(), ErrorKind::PermissionDenied);
    }

    #[test]
    fn threads_beyond_the_budget_are_refused_until_one_finishes() {
        let egress = Egress::new(Policy::strict(), 1);
        let (release, hold) = channel::<()>();
        assert!(egress.spawn(move || {
            let _ = hold.recv();
        }));
        assert!(!egress.spawn(|| {}));
        drop(release);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !egress.spawn(|| {}) {
            assert!(std::time::Instant::now() < deadline, "the slot was never released");
            thread::yield_now();
        }
    }
}
