use std::{
    future::Future,
    io::{self, ErrorKind},
    net::{Ipv4Addr, Ipv6Addr, SocketAddr},
    time::Duration,
};

use thiserror::Error;
use tokio::{
    net::{TcpStream, UdpSocket},
    time::timeout,
};

use egress_policy::{Denial, Policy};

use super::{
    frame::{CloseReason, Destination},
    resolver::Resolver,
};

pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

const EPHEMERAL_PORT: u16 = 0;

#[derive(Debug, Error)]
pub enum ConnectError {
    #[error(transparent)]
    Denied(#[from] Denial),
    #[error("{host} did not resolve to any address")]
    Unresolved { host: String },
    #[error("the connection timed out after {} seconds", CONNECT_TIMEOUT.as_secs())]
    TimedOut,
    #[error("connect failed: {0}")]
    Io(#[from] io::Error),
}

impl ConnectError {
    #[must_use]
    pub fn close_reason(&self) -> CloseReason {
        match self {
            Self::Denied(_) => CloseReason::Blocked,
            Self::Unresolved { .. } => CloseReason::Unreachable,
            Self::TimedOut => CloseReason::ConnectTimeout,
            Self::Io(error) => close_reason_for_io(error.kind()),
        }
    }
}

const fn close_reason_for_io(kind: ErrorKind) -> CloseReason {
    match kind {
        ErrorKind::ConnectionRefused => CloseReason::Refused,
        ErrorKind::HostUnreachable | ErrorKind::NetworkUnreachable | ErrorKind::AddrNotAvailable => {
            CloseReason::Unreachable
        }
        ErrorKind::TimedOut => CloseReason::ConnectTimeout,
        _ => CloseReason::NetworkError,
    }
}

pub async fn connect_tcp(
    policy: &Policy,
    resolver: &Resolver,
    destination: &Destination,
) -> Result<TcpStream, ConnectError> {
    let attempt = async {
        let addresses = resolve_allowed(policy, resolver, destination).await?;
        let stream = first_success(&addresses, TcpStream::connect).await?;
        stream.set_nodelay(true)?;
        Ok(stream)
    };
    timeout(CONNECT_TIMEOUT, attempt).await.map_err(|_| ConnectError::TimedOut)?
}

pub async fn connect_udp(
    policy: &Policy,
    resolver: &Resolver,
    destination: &Destination,
) -> Result<UdpSocket, ConnectError> {
    let attempt = async {
        let addresses = resolve_allowed(policy, resolver, destination).await?;
        Ok(first_success(&addresses, bind_and_connect).await?)
    };
    timeout(CONNECT_TIMEOUT, attempt).await.map_err(|_| ConnectError::TimedOut)?
}

pub async fn resolve_allowed(
    policy: &Policy,
    resolver: &Resolver,
    destination: &Destination,
) -> Result<Vec<SocketAddr>, ConnectError> {
    policy.check_port(destination.port)?;
    let answers = resolver
        .resolve(&destination.host, destination.port)
        .await
        .map_err(|_| ConnectError::Unresolved { host: destination.host.clone() })?;
    let mut allowed = Vec::new();
    let mut first_denial = None;
    for address in answers {
        match policy.check_address(address.ip()) {
            Ok(()) => allowed.push(address),
            Err(denial) => {
                first_denial.get_or_insert(denial);
            }
        }
    }
    if allowed.is_empty() {
        return Err(first_denial.map_or_else(
            || ConnectError::Unresolved { host: destination.host.clone() },
            ConnectError::Denied,
        ));
    }
    Ok(allowed)
}

async fn first_success<T, F, Fut>(addresses: &[SocketAddr], attempt: F) -> io::Result<T>
where
    F: Fn(SocketAddr) -> Fut,
    Fut: Future<Output = io::Result<T>>,
{
    let mut last_error = None;
    for &address in addresses {
        match attempt(address).await {
            Ok(value) => return Ok(value),
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error.unwrap_or_else(|| io::Error::from(ErrorKind::AddrNotAvailable)))
}

async fn bind_and_connect(address: SocketAddr) -> io::Result<UdpSocket> {
    let local = match address {
        SocketAddr::V4(_) => SocketAddr::from((Ipv4Addr::UNSPECIFIED, EPHEMERAL_PORT)),
        SocketAddr::V6(_) => SocketAddr::from((Ipv6Addr::UNSPECIFIED, EPHEMERAL_PORT)),
    };
    let socket = UdpSocket::bind(local).await?;
    socket.connect(address).await?;
    Ok(socket)
}

#[cfg(test)]
mod tests {
    use std::{net::IpAddr, sync::Arc};

    use tokio::sync::Semaphore;

    use super::*;
    use crate::wisp::resolver;
    use egress_policy::{InterfaceTable, Interfaces, Prefix};

    fn destination(host: &str, port: u16) -> Destination {
        Destination { host: host.to_owned(), port }
    }

    fn resolver() -> Resolver {
        Resolver::system(1, Arc::new(Semaphore::new(1)))
    }

    #[test]
    fn io_kinds_map_to_wisp_reasons() {
        let cases = [
            (ErrorKind::ConnectionRefused, CloseReason::Refused),
            (ErrorKind::HostUnreachable, CloseReason::Unreachable),
            (ErrorKind::NetworkUnreachable, CloseReason::Unreachable),
            (ErrorKind::TimedOut, CloseReason::ConnectTimeout),
            (ErrorKind::ConnectionReset, CloseReason::NetworkError),
            (ErrorKind::PermissionDenied, CloseReason::NetworkError),
        ];
        for (kind, expected) in cases {
            assert_eq!(close_reason_for_io(kind), expected, "{kind:?}");
        }
    }

    #[test]
    fn error_variants_map_to_wisp_reasons() {
        let denied = ConnectError::Denied(Denial::Port(25));
        assert_eq!(denied.close_reason(), CloseReason::Blocked);
        assert_eq!(ConnectError::TimedOut.close_reason(), CloseReason::ConnectTimeout);
        assert_eq!(
            ConnectError::Unresolved { host: "nowhere.test".to_owned() }.close_reason(),
            CloseReason::Unreachable
        );
        let refused = ConnectError::Io(io::Error::from(ErrorKind::ConnectionRefused));
        assert_eq!(refused.close_reason(), CloseReason::Refused);
    }

    #[tokio::test]
    async fn blocked_port_is_refused_before_any_resolution() {
        let result = resolve_allowed(
            &Policy::strict(),
            &resolver(),
            &destination("name.that.never.resolves.invalid", 25),
        )
        .await;
        assert!(matches!(result, Err(ConnectError::Denied(Denial::Port(25)))));
    }

    #[tokio::test]
    async fn literal_addresses_are_checked_against_the_policy() {
        let strict = resolve_allowed(&Policy::strict(), &resolver(), &destination("127.0.0.1", 80)).await;
        assert!(matches!(strict, Err(ConnectError::Denied(Denial::Address(_)))));
        let private =
            resolve_allowed(&Policy::loopback_allowed(), &resolver(), &destination("192.168.1.10", 80)).await;
        assert!(matches!(private, Err(ConnectError::Denied(Denial::Address(_)))));
    }

    #[tokio::test]
    async fn allowed_literal_address_is_returned_unchanged() {
        let allowed =
            resolve_allowed(&Policy::loopback_allowed(), &resolver(), &destination("127.0.0.1", 8080)).await;
        let expected = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 8080);
        assert_eq!(allowed.ok(), Some(vec![expected]));
    }

    fn scripted_resolver(answers: Vec<SocketAddr>) -> Resolver {
        let lookup: Arc<resolver::LookupFn> = Arc::new(move |_, _| Ok(answers.clone()));
        Resolver::with_lookup(lookup, 1, Arc::new(Semaphore::new(1)))
    }

    #[tokio::test]
    async fn names_resolving_to_a_mix_keep_only_the_addresses_the_policy_allows() {
        let public = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)), 80);
        let private = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)), 80);
        let reserved = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(198, 18, 0, 7)), 80);
        let resolver = scripted_resolver(vec![private, reserved, public]);
        let allowed = resolve_allowed(&Policy::strict(), &resolver, &destination("mixed.test", 80)).await;
        assert_eq!(allowed.ok(), Some(vec![public]));
    }

    #[tokio::test]
    async fn names_resolving_only_to_denied_addresses_are_blocked() {
        let fake_ip = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(198, 19, 3, 4)), 80);
        let resolver = scripted_resolver(vec![fake_ip]);
        let result = resolve_allowed(&Policy::strict(), &resolver, &destination("fake-ip.test", 80)).await;
        assert!(matches!(result, Err(ConnectError::Denied(Denial::Address(_)))));
    }

    #[tokio::test]
    async fn names_resolving_to_the_host_own_prefix_are_blocked() {
        let own = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(8, 8, 4, 99)), 80);
        let interfaces = Interfaces::fixed(InterfaceTable::new(vec![Prefix::new(
            IpAddr::V4(Ipv4Addr::new(8, 8, 4, 1)),
            24,
        )]));
        let policy = Policy::strict().with_interfaces(interfaces);
        let result =
            resolve_allowed(&policy, &scripted_resolver(vec![own]), &destination("lan.test", 80)).await;
        assert!(matches!(result, Err(ConnectError::Denied(Denial::Address(_)))));
    }

    #[tokio::test]
    async fn names_that_resolve_to_nothing_are_unresolved() {
        let result =
            resolve_allowed(&Policy::strict(), &scripted_resolver(Vec::new()), &destination("void.test", 80))
                .await;
        assert!(matches!(result, Err(ConnectError::Unresolved { .. })));
    }

    #[tokio::test]
    async fn first_success_falls_through_to_the_next_address() {
        let first = SocketAddr::from((Ipv4Addr::LOCALHOST, 1));
        let second = SocketAddr::from((Ipv4Addr::LOCALHOST, 2));
        let attempt = |address: SocketAddr| async move {
            if address.port() == 1 { Err(io::Error::from(ErrorKind::ConnectionRefused)) } else { Ok(address) }
        };
        assert_eq!(first_success(&[first, second], attempt).await.ok(), Some(second));
    }

    #[tokio::test]
    async fn first_success_reports_the_last_error_when_all_fail() {
        let addresses =
            [SocketAddr::from((Ipv4Addr::LOCALHOST, 1)), SocketAddr::from((Ipv4Addr::LOCALHOST, 2))];
        let attempt = |address: SocketAddr| async move {
            let kind = if address.port() == 1 { ErrorKind::ConnectionRefused } else { ErrorKind::TimedOut };
            Err::<(), _>(io::Error::from(kind))
        };
        let error = first_success(&addresses, attempt).await.err();
        assert_eq!(error.map(|error| error.kind()), Some(ErrorKind::TimedOut));
    }
}
