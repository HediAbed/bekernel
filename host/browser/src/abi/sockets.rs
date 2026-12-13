use host_core::Handle;

use crate::abi::buffers::must;
use crate::js::{self, Arg, Js};

const WEB_SOCKET: &str = "WebSocket";
const BINARY_TYPE: &str = "binaryType";
const ARRAY_BUFFER: &str = "arraybuffer";
const ON_CLOSE: &str = "onclose";
const ON_MESSAGE: &str = "onmessage";
const SEND: &str = "send";
const CLOSE: &str = "close";
const BUFFERED_AMOUNT: &str = "bufferedAmount";

#[must_use]
pub fn open_socket(url: &str, tag: u32) -> Option<Handle> {
    let socket = js::construct_global(WEB_SOCKET, &[Arg::from(url)]).ok()?;
    must(socket.set(BINARY_TYPE, ARRAY_BUFFER));
    must(socket.set(ON_CLOSE, &js::callback(tag, true, 0)));
    must(socket.set(ON_MESSAGE, &js::callback(tag, false, 0)));
    Some(socket.into_handle())
}

pub fn send_socket(socket: Handle, bytes: &[u8]) {
    let view = must(js::own_view(bytes.as_ptr().addr(), bytes.len()));
    must(socket.call(SEND, &[Arg::from(&view)]));
}

pub fn close_socket(socket: Handle) {
    must(socket.call(CLOSE, &[]));
}

#[must_use]
pub fn socket_buffered(socket: Handle) -> usize {
    let amount = socket.get(BUFFERED_AMOUNT).map_or(0.0, |amount| amount.number());
    device_kit::number::exact_u64(amount).and_then(|bytes| usize::try_from(bytes).ok()).unwrap_or_default()
}
