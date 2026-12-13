use axum::{
    body::Body,
    http::{HeaderValue, StatusCode, header},
    response::Response,
};

const TEXT_PLAIN: &str = "text/plain; charset=utf-8";

pub const FORBIDDEN_HOST: &str = "forbidden host\n";
pub const FORBIDDEN_ORIGIN: &str = "forbidden origin\n";
pub const METHOD_NOT_ALLOWED: &str = "method not allowed\n";
pub const NOT_FOUND: &str = "not found\n";
pub const RANGE_NOT_SATISFIABLE: &str = "range not satisfiable\n";
pub const INTERNAL_ERROR: &str = "internal error\n";
pub const TOO_MANY_SESSIONS: &str = "too many sessions\n";

#[must_use]
pub fn plain(status: StatusCode, message: &'static str) -> Response {
    let mut response = Response::new(Body::from(message));
    *response.status_mut() = status;
    response.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static(TEXT_PLAIN));
    response
}
