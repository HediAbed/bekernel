use std::{
    borrow::Cow,
    fs::Metadata,
    io::{self, SeekFrom},
    path::Path,
    time::UNIX_EPOCH,
};

use axum::{
    body::Body,
    extract::State,
    http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri, header, header::InvalidHeaderValue},
    response::Response,
};
use thiserror::Error;
use tokio::{
    fs::File,
    io::{AsyncReadExt, AsyncSeekExt},
};
use tokio_util::io::ReaderStream;

use crate::{
    content_type, entity_tag,
    range::{self, ByteRange, RangeOutcome},
    reply, site_path,
    state::AppState,
};

const IMAGE_ROUTE_PREFIX: &str = "/image/";
const INDEX_FILE: &str = "index.html";
const REVALIDATE: &str = "no-cache";
const IMMUTABLE: &str = "public, max-age=31536000, immutable";
const LAYER_EXTENSION: &str = "erofs";
const STREAM_CHUNK_BYTES: usize = 128 * 1024;

#[derive(Debug, Error)]
enum FileError {
    #[error("not a regular file")]
    NotRegularFile,
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Header(#[from] InvalidHeaderValue),
}

impl FileError {
    fn into_response(self) -> Response {
        match self {
            Self::NotRegularFile => reply::plain(StatusCode::NOT_FOUND, reply::NOT_FOUND),
            Self::Io(error) if is_absent(&error) => reply::plain(StatusCode::NOT_FOUND, reply::NOT_FOUND),
            Self::Io(_) | Self::Header(_) => {
                reply::plain(StatusCode::INTERNAL_SERVER_ERROR, reply::INTERNAL_ERROR)
            }
        }
    }
}

fn is_absent(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory | io::ErrorKind::PermissionDenied
    )
}

#[derive(Debug)]
struct Target<'a> {
    path: Cow<'a, Path>,
    content_type: &'static str,
    cache_control: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Plan {
    NotModified,
    Full,
    Partial(ByteRange),
    Unsatisfiable,
}

pub async fn serve(State(state): State<AppState>, method: Method, uri: Uri, headers: HeaderMap) -> Response {
    let Some(target) = locate(&state, uri.path()).await else {
        return reply::plain(StatusCode::NOT_FOUND, reply::NOT_FOUND);
    };
    match respond(&method, &headers, &target).await {
        Ok(response) => response,
        Err(error) => error.into_response(),
    }
}

async fn locate<'a>(state: &'a AppState, url_path: &str) -> Option<Target<'a>> {
    if let Some(name) = url_path.strip_prefix(IMAGE_ROUTE_PREFIX) {
        let path = state.layers.resolve(name)?;
        return Some(Target {
            content_type: content_type::for_path(&path),
            cache_control: layer_cache_control(&path),
            path: Cow::Owned(path),
        });
    }
    let path = site_path::resolve(&state.site_dir, url_path)?;
    let path = match tokio::fs::metadata(&path).await {
        Ok(metadata) if metadata.is_dir() => path.join(INDEX_FILE),
        _ => path,
    };
    Some(Target {
        content_type: content_type::for_path(&path),
        cache_control: REVALIDATE,
        path: Cow::Owned(path),
    })
}

fn layer_cache_control(path: &Path) -> &'static str {
    if path.extension().is_some_and(|extension| extension == LAYER_EXTENSION) {
        IMMUTABLE
    } else {
        REVALIDATE
    }
}

async fn respond(method: &Method, headers: &HeaderMap, target: &Target<'_>) -> Result<Response, FileError> {
    let file = File::open(&target.path).await?;
    let metadata = file.metadata().await?;
    if !metadata.is_file() {
        return Err(FileError::NotRegularFile);
    }
    let length = metadata.len();
    let tag = entity_tag::format(length, modified_nanos(&metadata));
    let mut response = match plan(headers, length, &tag) {
        Plan::NotModified => status_only(StatusCode::NOT_MODIFIED),
        Plan::Unsatisfiable => unsatisfiable(length)?,
        Plan::Full => content(file, method, StatusCode::OK, target.content_type, 0, length).await?,
        Plan::Partial(selected) => partial(file, method, target.content_type, selected, length).await?,
    };
    validators(&mut response, &tag, target.cache_control)?;
    Ok(response)
}

fn modified_nanos(metadata: &Metadata) -> u128 {
    metadata
        .modified()
        .ok()
        .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |elapsed| elapsed.as_nanos())
}

fn plan(headers: &HeaderMap, length: u64, tag: &str) -> Plan {
    if text(headers, &header::IF_NONE_MATCH).is_some_and(|value| entity_tag::matches_any(value, tag)) {
        return Plan::NotModified;
    }
    let range_applies = text(headers, &header::IF_RANGE).is_none_or(|value| value.trim() == tag);
    let requested = text(headers, &header::RANGE).filter(|_| range_applies);
    match requested.map_or(RangeOutcome::Full, |value| range::resolve(value, length)) {
        RangeOutcome::Full => Plan::Full,
        RangeOutcome::Partial(selected) => Plan::Partial(selected),
        RangeOutcome::Unsatisfiable => Plan::Unsatisfiable,
    }
}

fn text<'a>(headers: &'a HeaderMap, name: &HeaderName) -> Option<&'a str> {
    headers.get(name)?.to_str().ok()
}

fn status_only(status: StatusCode) -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = status;
    response
}

fn unsatisfiable(length: u64) -> Result<Response, FileError> {
    let mut response = reply::plain(StatusCode::RANGE_NOT_SATISFIABLE, reply::RANGE_NOT_SATISFIABLE);
    let content_range = HeaderValue::from_str(&range::unsatisfied_content_range(length))?;
    response.headers_mut().insert(header::CONTENT_RANGE, content_range);
    Ok(response)
}

async fn partial(
    file: File,
    method: &Method,
    content_type: &'static str,
    selected: ByteRange,
    length: u64,
) -> Result<Response, FileError> {
    let status = StatusCode::PARTIAL_CONTENT;
    let mut response =
        content(file, method, status, content_type, selected.start, selected.byte_count()).await?;
    let content_range = HeaderValue::from_str(&range::content_range(selected, length))?;
    response.headers_mut().insert(header::CONTENT_RANGE, content_range);
    Ok(response)
}

async fn content(
    file: File,
    method: &Method,
    status: StatusCode,
    content_type: &'static str,
    start: u64,
    count: u64,
) -> Result<Response, FileError> {
    let body = if *method == Method::HEAD { Body::empty() } else { stream(file, start, count).await? };
    let mut response = Response::new(body);
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(count));
    headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static(range::UNIT));
    Ok(response)
}

async fn stream(mut file: File, start: u64, count: u64) -> io::Result<Body> {
    if start > 0 {
        file.seek(SeekFrom::Start(start)).await?;
    }
    Ok(Body::from_stream(ReaderStream::with_capacity(file.take(count), STREAM_CHUNK_BYTES)))
}

fn validators(
    response: &mut Response,
    tag: &str,
    cache_control: &'static str,
) -> Result<(), InvalidHeaderValue> {
    let headers = response.headers_mut();
    headers.insert(header::ETAG, HeaderValue::from_str(tag)?);
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache_control));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LENGTH: u64 = 1000;
    const TAG: &str = "\"3e8-1\"";

    fn headers(pairs: &[(HeaderName, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.insert(name.clone(), HeaderValue::from_str(value).unwrap());
        }
        map
    }

    #[test]
    fn only_a_layer_file_is_cached_for_good_and_the_manifest_is_always_revalidated() {
        assert_eq!(layer_cache_control(Path::new("/layers/desktop-0123.erofs")), IMMUTABLE);
        assert_eq!(layer_cache_control(Path::new("/layers/layers.json")), REVALIDATE);
        assert_eq!(layer_cache_control(Path::new("/layers/erofs")), REVALIDATE);
    }

    #[test]
    fn plain_request_gets_the_full_body() {
        assert_eq!(plan(&HeaderMap::new(), LENGTH, TAG), Plan::Full);
    }

    #[test]
    fn matching_validator_short_circuits_to_not_modified() {
        let request = headers(&[(header::IF_NONE_MATCH, TAG), (header::RANGE, "bytes=0-9")]);
        assert_eq!(plan(&request, LENGTH, TAG), Plan::NotModified);
    }

    #[test]
    fn stale_validator_does_not_trigger_not_modified() {
        let request = headers(&[(header::IF_NONE_MATCH, "\"stale\"")]);
        assert_eq!(plan(&request, LENGTH, TAG), Plan::Full);
    }

    #[test]
    fn range_is_honoured_without_if_range() {
        let request = headers(&[(header::RANGE, "bytes=10-19")]);
        assert_eq!(plan(&request, LENGTH, TAG), Plan::Partial(ByteRange { start: 10, end: 19 }));
    }

    #[test]
    fn range_is_honoured_when_if_range_matches() {
        let request = headers(&[(header::RANGE, "bytes=10-19"), (header::IF_RANGE, TAG)]);
        assert_eq!(plan(&request, LENGTH, TAG), Plan::Partial(ByteRange { start: 10, end: 19 }));
    }

    #[test]
    fn range_is_ignored_when_if_range_is_stale() {
        let request = headers(&[(header::RANGE, "bytes=10-19"), (header::IF_RANGE, "\"stale\"")]);
        assert_eq!(plan(&request, LENGTH, TAG), Plan::Full);
    }

    #[test]
    fn range_past_the_end_is_unsatisfiable() {
        let request = headers(&[(header::RANGE, "bytes=5000-")]);
        assert_eq!(plan(&request, LENGTH, TAG), Plan::Unsatisfiable);
    }
}
