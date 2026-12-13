use std::{
    io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
};

use tokio::net::TcpListener;

use crate::{error::ServerError, headers::LOCALHOST};

#[must_use]
pub fn loopback_candidates(host: &str, port: u16) -> Option<Vec<SocketAddr>> {
    if host.eq_ignore_ascii_case(LOCALHOST) {
        return Some(vec![
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port),
            SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), port),
        ]);
    }
    host.parse::<IpAddr>()
        .ok()
        .filter(IpAddr::is_loopback)
        .map(|address| vec![SocketAddr::new(address, port)])
}

pub fn require_loopback(address: SocketAddr) -> Result<SocketAddr, ServerError> {
    if address.ip().is_loopback() {
        Ok(address)
    } else {
        Err(ServerError::NotLoopback { address: address.to_string() })
    }
}

pub async fn bind_loopback(host: &str, port: u16) -> Result<TcpListener, ServerError> {
    let candidates = loopback_candidates(host, port)
        .ok_or_else(|| ServerError::NotLoopback { address: host.to_owned() })?;
    let mut last_error = None;
    for candidate in candidates {
        match TcpListener::bind(candidate).await {
            Ok(listener) => return confirm_loopback(listener, host, port),
            Err(error) => last_error = Some(error),
        }
    }
    let source = last_error.unwrap_or_else(|| io::Error::from(io::ErrorKind::AddrNotAvailable));
    Err(ServerError::Bind { address: format!("{host}:{port}"), source })
}

fn confirm_loopback(listener: TcpListener, host: &str, port: u16) -> Result<TcpListener, ServerError> {
    let bound = listener
        .local_addr()
        .map_err(|source| ServerError::Bind { address: format!("{host}:{port}"), source })?;
    require_loopback(bound)?;
    Ok(listener)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addr(text: &str) -> SocketAddr {
        text.parse().unwrap()
    }

    #[test]
    fn localhost_maps_to_both_loopback_families_without_resolution() {
        assert_eq!(
            loopback_candidates("localhost", 7317),
            Some(vec![addr("127.0.0.1:7317"), addr("[::1]:7317")])
        );
        assert_eq!(loopback_candidates("LocalHost", 80), Some(vec![addr("127.0.0.1:80"), addr("[::1]:80")]));
    }

    #[test]
    fn loopback_literals_map_to_themselves() {
        assert_eq!(loopback_candidates("127.0.0.1", 9), Some(vec![addr("127.0.0.1:9")]));
        assert_eq!(loopback_candidates("::1", 9), Some(vec![addr("[::1]:9")]));
    }

    #[test]
    fn everything_else_has_no_candidates() {
        for host in ["0.0.0.0", "::", "192.168.1.5", "example.com", "", "[::1]", "localhost.example.com"] {
            assert_eq!(loopback_candidates(host, 9), None, "{host}");
        }
    }

    #[test]
    fn bound_address_must_be_loopback() {
        for text in ["127.0.0.1:1", "127.8.9.10:1", "[::1]:1"] {
            assert_eq!(require_loopback(addr(text)).unwrap(), addr(text));
        }
        for text in ["0.0.0.0:1", "192.168.1.5:1", "10.0.0.1:1", "[::]:1", "[2606:4700::1]:1", "8.8.8.8:1"] {
            assert!(matches!(require_loopback(addr(text)), Err(ServerError::NotLoopback { .. })), "{text}");
        }
    }

    #[tokio::test]
    async fn binding_localhost_yields_a_loopback_listener() {
        let listener = bind_loopback("localhost", 0).await.unwrap();
        assert!(listener.local_addr().unwrap().ip().is_loopback());
    }

    #[tokio::test]
    async fn binding_a_non_loopback_host_is_refused_before_any_socket_is_opened() {
        let error = bind_loopback("0.0.0.0", 0).await.unwrap_err();
        assert!(matches!(error, ServerError::NotLoopback { .. }));
    }
}
