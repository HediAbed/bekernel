use std::{io, sync::Arc, time::Duration};

use egress_policy::{InterfaceSource, Interfaces};
use tokio::{task::spawn_blocking, time::sleep};

pub const REFRESH_PERIOD: Duration = Duration::from_secs(30);

pub fn monitor<S: InterfaceSource>(source: S, period: Duration) -> io::Result<Interfaces> {
    let interfaces = Interfaces::from_source(&source)?;
    tokio::spawn(refresh(interfaces.clone(), Arc::new(source), period));
    Ok(interfaces)
}

const MONITOR_ONLY_HANDLE: usize = 1;

async fn refresh<S: InterfaceSource>(interfaces: Interfaces, source: Arc<S>, period: Duration) {
    loop {
        sleep(period).await;
        if interfaces.handles() == MONITOR_ONLY_HANDLE {
            return;
        }
        let snapshot_source = Arc::clone(&source);
        if let Ok(Ok(table)) = spawn_blocking(move || snapshot_source.snapshot()).await {
            interfaces.replace(table);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{net::IpAddr, sync::Mutex};

    use egress_policy::{InterfaceTable, Prefix};

    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    fn table(prefixes: &[Prefix]) -> InterfaceTable {
        InterfaceTable::new(prefixes.to_vec())
    }

    struct Scripted {
        tables: Mutex<Vec<io::Result<InterfaceTable>>>,
    }

    impl InterfaceSource for Scripted {
        fn snapshot(&self) -> io::Result<InterfaceTable> {
            let mut tables = self.tables.lock().unwrap();
            if tables.len() > 1 { tables.remove(0) } else { Err(io::Error::other("script exhausted")) }
        }
    }

    async fn becomes(interfaces: &Interfaces, address: IpAddr, expected: bool) -> bool {
        for _ in 0..200 {
            if interfaces.contains(address) == expected {
                return true;
            }
            sleep(Duration::from_millis(10)).await;
        }
        false
    }

    #[tokio::test]
    async fn monitor_picks_up_new_addresses_and_survives_failed_refreshes() {
        let source = Scripted {
            tables: Mutex::new(vec![
                Ok(table(&[Prefix::new(ip("8.8.4.4"), 32)])),
                Err(io::Error::other("enumeration failed")),
                Ok(table(&[Prefix::new(ip("8.8.8.8"), 32)])),
                Ok(InterfaceTable::default()),
            ]),
        };
        let interfaces = monitor(source, Duration::from_millis(20)).unwrap();
        assert!(interfaces.contains(ip("8.8.4.4")));
        assert!(becomes(&interfaces, ip("8.8.8.8"), true).await);
        assert!(!interfaces.contains(ip("8.8.4.4")));
    }

    #[tokio::test]
    async fn monitor_fails_when_the_first_snapshot_fails() {
        let source = Scripted { tables: Mutex::new(vec![Err(io::Error::other("no interfaces"))]) };
        assert!(monitor(source, Duration::from_secs(1)).is_err());
    }
}
