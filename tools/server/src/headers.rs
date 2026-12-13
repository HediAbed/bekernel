use axum::{
    extract::Request,
    http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header},
    middleware::Next,
    response::Response,
};

use crate::{reply, wisp};

const ALLOWED_METHODS: &str = "GET, HEAD";
pub const LOCALHOST: &str = "localhost";
const LOOPBACK_HOSTS: [&str; 3] = [LOCALHOST, "127.0.0.1", "::1"];
const ORIGIN_SCHEMES: [&str; 2] = ["http://", "https://"];
const IPV6_BRACKET_OPEN: char = '[';
const IPV6_BRACKET_CLOSE: char = ']';
const PORT_SEPARATOR: char = ':';

static SECURITY_HEADERS: [(HeaderName, HeaderValue); 6] = [
    (HeaderName::from_static("cross-origin-opener-policy"), HeaderValue::from_static("same-origin")),
    (HeaderName::from_static("cross-origin-embedder-policy"), HeaderValue::from_static("require-corp")),
    (HeaderName::from_static("cross-origin-resource-policy"), HeaderValue::from_static("same-origin")),
    (HeaderName::from_static("x-content-type-options"), HeaderValue::from_static("nosniff")),
    (HeaderName::from_static("referrer-policy"), HeaderValue::from_static("no-referrer")),
    (
        HeaderName::from_static("content-security-policy"),
        HeaderValue::from_static(
            "default-src 'self'; \
             script-src 'self' 'wasm-unsafe-eval' blob:; \
             worker-src 'self' blob:; \
             connect-src 'self'; \
             img-src 'self' data: blob:; \
             style-src 'self'; \
             object-src 'none'; \
             base-uri 'none'; \
             frame-ancestors 'none'; \
             form-action 'none'",
        ),
    ),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rejection {
    ForbiddenHost,
    MethodNotAllowed,
    ForbiddenOrigin,
    UnknownUpgrade,
}

impl Rejection {
    fn into_response(self) -> Response {
        match self {
            Self::ForbiddenHost => reply::plain(StatusCode::FORBIDDEN, reply::FORBIDDEN_HOST),
            Self::ForbiddenOrigin => reply::plain(StatusCode::FORBIDDEN, reply::FORBIDDEN_ORIGIN),
            Self::UnknownUpgrade => reply::plain(StatusCode::NOT_FOUND, reply::NOT_FOUND),
            Self::MethodNotAllowed => {
                let mut response = reply::plain(StatusCode::METHOD_NOT_ALLOWED, reply::METHOD_NOT_ALLOWED);
                response.headers_mut().insert(header::ALLOW, HeaderValue::from_static(ALLOWED_METHODS));
                response
            }
        }
    }
}

pub async fn guard(request: Request, next: Next) -> Response {
    let mut response = match rejection(&request) {
        Some(rejection) => rejection.into_response(),
        None => next.run(request).await,
    };
    let headers = response.headers_mut();
    for (name, value) in &SECURITY_HEADERS {
        headers.insert(name.clone(), value.clone());
    }
    response
}

fn rejection(request: &Request) -> Option<Rejection> {
    let headers = request.headers();
    let host = header_text(headers, &header::HOST);
    if !host.is_some_and(is_loopback_authority) {
        return Some(Rejection::ForbiddenHost);
    }
    if !matches!(*request.method(), Method::GET | Method::HEAD) {
        return Some(Rejection::MethodNotAllowed);
    }
    if !headers.contains_key(header::UPGRADE) {
        return None;
    }
    if request.uri().path() != wisp::PATH {
        return Some(Rejection::UnknownUpgrade);
    }
    let origin = header_text(headers, &header::ORIGIN);
    (!is_loopback_page_origin(host, origin)).then_some(Rejection::ForbiddenOrigin)
}

fn header_text<'a>(headers: &'a HeaderMap, name: &HeaderName) -> Option<&'a str> {
    headers.get(name)?.to_str().ok()
}

#[must_use]
pub fn is_loopback_host(host: &str) -> bool {
    LOOPBACK_HOSTS.iter().any(|known| known.eq_ignore_ascii_case(host))
}

#[must_use]
pub fn is_loopback_authority(authority: &str) -> bool {
    host_of(authority).is_some_and(is_loopback_host)
}

#[must_use]
pub fn is_loopback_page_origin(host: Option<&str>, origin: Option<&str>) -> bool {
    let (Some(host), Some(origin)) = (host, origin) else {
        return false;
    };
    is_loopback_authority(host)
        && origin_authority(origin).is_some_and(|authority| authority.eq_ignore_ascii_case(host))
}

fn origin_authority(origin: &str) -> Option<&str> {
    ORIGIN_SCHEMES.iter().find_map(|scheme| origin.strip_prefix(scheme))
}

fn host_of(authority: &str) -> Option<&str> {
    let (host, port) = match authority.strip_prefix(IPV6_BRACKET_OPEN) {
        Some(bracketed) => split_bracketed(bracketed)?,
        None => {
            authority.split_once(PORT_SEPARATOR).map_or((authority, None), |(host, port)| (host, Some(port)))
        }
    };
    port.is_none_or(is_port).then_some(host)
}

fn split_bracketed(rest: &str) -> Option<(&str, Option<&str>)> {
    let (host, tail) = rest.split_once(IPV6_BRACKET_CLOSE)?;
    if !host.contains(PORT_SEPARATOR) {
        return None;
    }
    if tail.is_empty() {
        return Some((host, None));
    }
    Some((host, Some(tail.strip_prefix(PORT_SEPARATOR)?)))
}

fn is_port(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit()) && text.parse::<u16>().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_authorities_are_accepted() {
        for authority in [
            "localhost",
            "localhost:7317",
            "LocalHost:80",
            "127.0.0.1",
            "127.0.0.1:7317",
            "[::1]",
            "[::1]:7317",
        ] {
            assert!(is_loopback_authority(authority), "{authority}");
        }
    }

    #[test]
    fn foreign_and_malformed_authorities_are_rejected() {
        for authority in [
            "",
            "example.com",
            "example.com:7317",
            "localhost.example.com",
            "evil.com@localhost",
            "localhost@evil.com",
            "127.0.0.2",
            "10.0.0.1:7317",
            "::1",
            "[localhost]",
            "[::1",
            "[::1]x",
            "[::2]",
            "localhost:",
            "localhost:port",
            "localhost:99999",
            "localhost:+80",
            "localhost:80:80",
        ] {
            assert!(!is_loopback_authority(authority), "{authority}");
        }
    }

    #[test]
    fn page_origin_must_match_host_exactly() {
        assert!(is_loopback_page_origin(Some("127.0.0.1:7317"), Some("http://127.0.0.1:7317")));
        assert!(is_loopback_page_origin(Some("localhost:7317"), Some("http://LOCALHOST:7317")));
        assert!(is_loopback_page_origin(Some("[::1]:7317"), Some("https://[::1]:7317")));
    }

    #[test]
    fn page_origin_rejects_mismatch_or_absence() {
        assert!(!is_loopback_page_origin(Some("127.0.0.1:7317"), None));
        assert!(!is_loopback_page_origin(None, Some("http://127.0.0.1:7317")));
        assert!(!is_loopback_page_origin(Some("127.0.0.1:7317"), Some("http://127.0.0.1:7318")));
        assert!(!is_loopback_page_origin(Some("127.0.0.1:7317"), Some("http://localhost:7317")));
        assert!(!is_loopback_page_origin(Some("127.0.0.1:7317"), Some("null")));
        assert!(!is_loopback_page_origin(Some("127.0.0.1:7317"), Some("ftp://127.0.0.1:7317")));
        assert!(!is_loopback_page_origin(Some("127.0.0.1:7317"), Some("http://127.0.0.1:7317/path")));
        assert!(!is_loopback_page_origin(Some("example.com"), Some("http://example.com")));
    }

    #[test]
    fn loopback_hosts_match_case_insensitively() {
        assert!(is_loopback_host("LOCALHOST"));
        assert!(is_loopback_host("::1"));
        assert!(!is_loopback_host("[::1]"));
        assert!(!is_loopback_host("0.0.0.0"));
    }
}
