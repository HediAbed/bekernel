use host_browser::js::{self, Js};
use host_browser::{BrowserPlatform, Handle, abi, request};
use host_core::{Body, Transport, TransportError};

use crate::harness::{Case, Run, asynchronous, ensure, ensure_eq};

const MANIFEST: &str = "/image/layers.json";
const LOCATION: &str = "location";
const ORIGIN: &str = "origin";
const FIRST_TWO: &str = "bytes=0-1";
const PARTIAL: u32 = 206;
const ROOM: usize = 2;
const TOO_SMALL: usize = 1;
const CACHE: &str = "default";
const CONTENT_RANGE: &str = "content-range";
const NOT_A_HEADER: &str = "x-not-a-header";
const RANGE_START: &str = "bytes 0-1/";

pub fn cases() -> Vec<Case> {
    vec![
        asynchronous(
            "starts a range request with the range it is given and reports the status and the headers",
            range_request,
        ),
        asynchronous(
            "copies a body into a buffer as it arrives and reports the bytes so far and when it ended",
            copies_a_body,
        ),
        asynchronous(
            "reports a body that is longer than its buffer as a failure and not as bytes",
            refuses_a_long_body,
        ),
    ]
}

fn manifest_url() -> Result<String, String> {
    let origin = js::global(LOCATION).get(ORIGIN).map_err(|_| "no origin".to_owned())?.text();
    Ok(format!("{origin}{MANIFEST}"))
}

async fn fetched(range: &str) -> Result<Handle, String> {
    let (tag, reply) =
        request(
            |event| {
                if event.failed { Err(abi::error_message_of(event.value())) } else { Ok(event.keep()) }
            },
        );
    abi::start_fetch(&manifest_url()?, range, CACHE, tag);
    reply.await
}

fn range_request() -> Run {
    Box::pin(async {
        let response = fetched(FIRST_TWO).await?;
        let status = abi::response_status(response);
        let range = abi::header_of(response, CONTENT_RANGE);
        let missing = abi::header_of(response, NOT_A_HEADER);
        abi::cancel_body(response);
        abi::release(response);
        ensure_eq(&status, &PARTIAL, "the status")?;
        ensure(range.as_deref().is_some_and(|text| text.starts_with(RANGE_START)), || {
            format!("the range header is {range:?}")
        })?;
        ensure_eq(&missing, &None, "a header that is not there")
    })
}

async fn drain(response: Handle, buffer: Handle) -> Vec<Result<Body, TransportError>> {
    let platform = BrowserPlatform::default();
    let items = platform.stream(response, buffer, ROOM);
    let mut seen = Vec::new();
    loop {
        let item = items.next().await;
        let last = item.as_ref().map_or(true, |body| body.finished);
        seen.push(item);
        if last {
            return seen;
        }
    }
}

fn copies_a_body() -> Run {
    Box::pin(async {
        let response = fetched(FIRST_TWO).await?;
        let buffer = abi::new_buffer(ROOM);
        let seen = drain(response, buffer).await;
        let mut bytes = [0_u8; ROOM];
        abi::copy_to_memory(js::OWN_MEMORY, &mut bytes, buffer, 0);
        abi::release(buffer);
        abi::release(response);
        let last = seen.last().and_then(|item| item.as_ref().ok()).copied();
        ensure_eq(&last, &Some(Body { received: ROOM, finished: true }), "how the body ended")?;
        ensure(bytes.iter().all(|byte| *byte != 0), || format!("the buffer holds {bytes:?}"))
    })
}

fn refuses_a_long_body() -> Run {
    Box::pin(async {
        let response = fetched(FIRST_TWO).await?;
        let buffer = abi::new_buffer(TOO_SMALL);
        let seen = drain(response, buffer).await;
        abi::release(buffer);
        abi::release(response);
        let failed = seen.last().is_some_and(Result::is_err);
        let reported_bytes =
            seen.iter().filter_map(|item| item.as_ref().ok()).any(|body| body.received > TOO_SMALL);
        ensure(failed && !reported_bytes, || format!("the body ended as {:?}", seen.last()))
    })
}
