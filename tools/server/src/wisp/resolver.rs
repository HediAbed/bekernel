use std::{
    fmt, io,
    net::{IpAddr, SocketAddr, ToSocketAddrs},
    sync::Arc,
};

use tokio::{sync::Semaphore, task::spawn_blocking};

pub type LookupFn = dyn Fn(&str, u16) -> io::Result<Vec<SocketAddr>> + Send + Sync;

#[derive(Clone)]
pub struct Resolver {
    lookup: Arc<LookupFn>,
    session_permits: Arc<Semaphore>,
    global_permits: Arc<Semaphore>,
}

impl fmt::Debug for Resolver {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Resolver")
            .field("session_permits", &self.session_permits.available_permits())
            .field("global_permits", &self.global_permits.available_permits())
            .finish_non_exhaustive()
    }
}

impl Resolver {
    #[must_use]
    pub fn system(session_lookups: usize, global_permits: Arc<Semaphore>) -> Self {
        Self::with_lookup(Arc::new(system_lookup), session_lookups, global_permits)
    }

    #[must_use]
    pub fn with_lookup(
        lookup: Arc<LookupFn>,
        session_lookups: usize,
        global_permits: Arc<Semaphore>,
    ) -> Self {
        Self { lookup, session_permits: Arc::new(Semaphore::new(session_lookups)), global_permits }
    }

    pub async fn resolve(&self, host: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
        if let Ok(address) = host.parse::<IpAddr>() {
            return Ok(vec![SocketAddr::new(address, port)]);
        }
        let session = Arc::clone(&self.session_permits).acquire_owned().await.map_err(io::Error::other)?;
        let global = Arc::clone(&self.global_permits).acquire_owned().await.map_err(io::Error::other)?;
        let lookup = Arc::clone(&self.lookup);
        let host = host.to_owned();
        spawn_blocking(move || {
            let result = lookup(&host, port);
            drop((session, global));
            result
        })
        .await
        .map_err(io::Error::other)?
    }
}

fn system_lookup(host: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
    (host, port).to_socket_addrs().map(Iterator::collect)
}

#[cfg(test)]
mod tests {
    use std::{
        io::ErrorKind,
        net::Ipv4Addr,
        sync::{
            Mutex,
            atomic::{AtomicUsize, Ordering},
            mpsc,
        },
        time::Duration,
    };

    use tokio::time::{sleep, timeout};

    use super::*;

    const ANSWER: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)), 80);
    const SETTLE: Duration = Duration::from_millis(150);
    const PATIENCE: Duration = Duration::from_secs(5);

    struct Gate {
        started: Arc<AtomicUsize>,
        release: Mutex<mpsc::Receiver<()>>,
    }

    fn gated_resolver(
        session_lookups: usize,
        global_lookups: usize,
    ) -> (Resolver, Arc<AtomicUsize>, mpsc::Sender<()>) {
        let (release_sender, release_receiver) = mpsc::channel();
        let gate =
            Arc::new(Gate { started: Arc::new(AtomicUsize::new(0)), release: Mutex::new(release_receiver) });
        let started = Arc::clone(&gate.started);
        let lookup: Arc<LookupFn> = Arc::new(move |_, _| {
            gate.started.fetch_add(1, Ordering::SeqCst);
            gate.release.lock().unwrap().recv().ok();
            Ok(vec![ANSWER])
        });
        let resolver =
            Resolver::with_lookup(lookup, session_lookups, Arc::new(Semaphore::new(global_lookups)));
        (resolver, started, release_sender)
    }

    #[tokio::test]
    async fn ip_literals_skip_the_lookup_and_the_permits() {
        let (resolver, started, _release) = gated_resolver(0, 0);
        let answer = timeout(PATIENCE, resolver.resolve("8.8.8.8", 80)).await.unwrap().unwrap();
        assert_eq!(answer, vec![ANSWER]);
        let v6 = timeout(PATIENCE, resolver.resolve("::1", 443)).await.unwrap().unwrap();
        assert_eq!(v6, vec![SocketAddr::new(IpAddr::V6(std::net::Ipv6Addr::LOCALHOST), 443)]);
        assert_eq!(started.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn names_are_resolved_through_the_injected_lookup() {
        let (resolver, started, release) = gated_resolver(1, 1);
        release.send(()).unwrap();
        let answer = timeout(PATIENCE, resolver.resolve("example.test", 80)).await.unwrap().unwrap();
        assert_eq!(answer, vec![ANSWER]);
        assert_eq!(started.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn session_permit_is_held_until_the_blocking_lookup_returns() {
        let (resolver, started, release) = gated_resolver(1, 8);
        let abandoned = tokio::spawn({
            let resolver = resolver.clone();
            async move { resolver.resolve("a.test", 80).await }
        });
        while started.load(Ordering::SeqCst) == 0 {
            sleep(Duration::from_millis(5)).await;
        }
        abandoned.abort();
        let queued = tokio::spawn({
            let resolver = resolver.clone();
            async move { resolver.resolve("b.test", 80).await }
        });
        sleep(SETTLE).await;
        assert_eq!(started.load(Ordering::SeqCst), 1, "second lookup started while the first still blocked");
        release.send(()).unwrap();
        release.send(()).unwrap();
        timeout(PATIENCE, queued).await.unwrap().unwrap().unwrap();
        assert_eq!(started.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn global_permit_is_shared_across_resolvers_and_released_on_return() {
        let global = Arc::new(Semaphore::new(1));
        let (release_sender, release_receiver) = mpsc::channel::<()>();
        let release_receiver = Arc::new(Mutex::new(release_receiver));
        let started = Arc::new(AtomicUsize::new(0));
        let lookup: Arc<LookupFn> = {
            let started = Arc::clone(&started);
            Arc::new(move |_, _| {
                started.fetch_add(1, Ordering::SeqCst);
                release_receiver.lock().unwrap().recv().ok();
                Ok(vec![ANSWER])
            })
        };
        let first = Resolver::with_lookup(Arc::clone(&lookup), 4, Arc::clone(&global));
        let second = Resolver::with_lookup(lookup, 4, Arc::clone(&global));
        let first_task = tokio::spawn(async move { first.resolve("a.test", 80).await });
        while started.load(Ordering::SeqCst) == 0 {
            sleep(Duration::from_millis(5)).await;
        }
        first_task.abort();
        let second_task = tokio::spawn(async move { second.resolve("b.test", 80).await });
        sleep(SETTLE).await;
        assert_eq!(started.load(Ordering::SeqCst), 1);
        assert_eq!(global.available_permits(), 0);
        release_sender.send(()).unwrap();
        release_sender.send(()).unwrap();
        timeout(PATIENCE, second_task).await.unwrap().unwrap().unwrap();
        assert_eq!(global.available_permits(), 1);
    }

    #[tokio::test]
    async fn lookup_errors_are_propagated_and_release_the_permits() {
        let global = Arc::new(Semaphore::new(1));
        let lookup: Arc<LookupFn> = Arc::new(|_, _| Err(io::Error::from(ErrorKind::NotFound)));
        let resolver = Resolver::with_lookup(lookup, 1, Arc::clone(&global));
        for _ in 0..3 {
            let error = timeout(PATIENCE, resolver.resolve("missing.test", 80)).await.unwrap().unwrap_err();
            assert_eq!(error.kind(), ErrorKind::NotFound);
        }
        assert_eq!(global.available_permits(), 1);
    }
}
