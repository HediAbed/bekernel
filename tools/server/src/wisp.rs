mod activity;
pub mod connect;
pub mod flow;
pub mod frame;
pub mod host;
pub mod interfaces;
pub mod limits;
pub mod resolver;
pub mod session;
mod stream;

use std::sync::Arc;

use axum::{
    extract::{State, ws::WebSocketUpgrade},
    http::StatusCode,
    response::Response,
};
use tokio::sync::Semaphore;

use self::limits::Limits;
use crate::{reply, state::AppState};
use egress_policy::Policy;

pub const PATH: &str = "/wisp/";

const MAX_PACKET_BYTES: usize = 64 * 1024;
const MAX_MESSAGE_BYTES: usize = MAX_PACKET_BYTES + frame::HEADER_LEN;

#[derive(Debug)]
pub struct Wisp {
    policy: Policy,
    limits: Limits,
    sessions: Arc<Semaphore>,
    lookups: Arc<Semaphore>,
}

impl Wisp {
    #[must_use]
    pub fn new(policy: Policy, limits: Limits) -> Self {
        Self {
            policy,
            limits,
            sessions: Arc::new(Semaphore::new(limits.max_sessions)),
            lookups: Arc::new(Semaphore::new(limits.global_lookups)),
        }
    }
}

pub async fn upgrade(State(state): State<AppState>, handshake: WebSocketUpgrade) -> Response {
    let wisp = Arc::clone(&state.wisp);
    let Ok(permit) = Arc::clone(&wisp.sessions).try_acquire_owned() else {
        return reply::plain(StatusCode::SERVICE_UNAVAILABLE, reply::TOO_MANY_SESSIONS);
    };
    handshake
        .max_message_size(MAX_MESSAGE_BYTES)
        .max_frame_size(MAX_MESSAGE_BYTES)
        .on_upgrade(move |socket| session::run(socket, wisp, permit))
}
