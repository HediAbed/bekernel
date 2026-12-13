use std::time::Duration;

const MEBIBYTE: usize = 1024 * 1024;
const SECONDS_PER_MINUTE: u64 = 60;

const MAX_SESSIONS: usize = 16;
const SESSION_BYTE_BUDGET: usize = 32 * MEBIBYTE;
const SESSION_LOOKUPS: usize = 4;
const GLOBAL_LOOKUPS: usize = 32;
const SEND_TIMEOUT: Duration = Duration::from_secs(30);
const RELAY_IDLE_TIMEOUT: Duration = Duration::from_secs(30 * SECONDS_PER_MINUTE);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub max_sessions: usize,
    pub session_byte_budget: usize,
    pub session_lookups: usize,
    pub global_lookups: usize,
    pub send_timeout: Duration,
    pub relay_idle_timeout: Duration,
}

impl Limits {
    pub const DEFAULT: Self = Self {
        max_sessions: MAX_SESSIONS,
        session_byte_budget: SESSION_BYTE_BUDGET,
        session_lookups: SESSION_LOOKUPS,
        global_lookups: GLOBAL_LOOKUPS,
        send_timeout: SEND_TIMEOUT,
        relay_idle_timeout: RELAY_IDLE_TIMEOUT,
    };
}
