use std::thread;
use std::time::{Duration, Instant};

use crate::events::Remote;
use crate::vsock::{SessionReader, SessionWriter, VsockError, VsockStream};

const TERMINAL_PORT: u32 = 1022;
const PROTOCOL_VERSION: u16 = 1;
const FRAME_HEADER_BYTES: usize = 4;
const LENGTH_LOW_AT: usize = 2;
const LENGTH_HIGH_AT: usize = 3;
const MAX_PAYLOAD_BYTES: usize = 65535;
const FRAME_OPEN: u8 = 1;
const FRAME_OPENED: u8 = 1;
const FRAME_DATA: u8 = 2;
const FRAME_EXIT: u8 = 4;
const FRAME_ERROR: u8 = 5;
const FRAME_EOF: u8 = 7;
const FRAME_STDERR: u8 = 8;
const OPTION_ARGUMENT: u8 = 3;
const OPTION_PIPES: u8 = 5;
const OPTION_USER: u8 = 7;
const OPTION_CRITICAL: u8 = 128;
const SIZE_BYTES: usize = 8;
const OPENED_BYTES: usize = 14;
const EXIT_HOW_CODE: u8 = 0;
const EXIT_HOW_SIGNAL: u8 = 1;
const EXIT_PAYLOAD_BYTES: usize = 3;
const ROOT_USERS: [&str; 3] = ["", "root", "0"];
pub const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const CONNECT_RETRY: Duration = Duration::from_millis(100);
const OUTPUT_TAIL_BYTES: usize = 64 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum ExecError {
    #[error("no terminal server answered on vsock port {TERMINAL_PORT} before the deadline")]
    NoServer,
    #[error("the guest closed the connection before it opened the session")]
    ClosedEarly,
    #[error("the guest reports: {0}")]
    Remote(String),
    #[error("the session is not in the protocol: {0}")]
    Protocol(String),
    #[error("the session was lost before the program exited: {0}")]
    Lost(VsockError),
    #[error("the session ended before the program exited")]
    Truncated,
    #[error("a frame payload of {0} bytes does not fit a frame")]
    FrameTooLarge(usize),
    #[error("no program was named to run")]
    EmptyProgram,
    #[error("an option value of {0} bytes does not fit its length field")]
    OptionTooLarge(usize),
}

#[derive(Debug, Clone)]
pub struct ExecRequest<'a> {
    pub file: &'a str,
    pub args: &'a [String],
    pub user: &'a str,
    pub connect_timeout: Duration,
    pub session_timeout: Duration,
}

#[derive(Debug, Clone, Default)]
pub struct ExecOutcome {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub exit_code: Option<i32>,
}

struct Frame {
    kind: u8,
    payload: Vec<u8>,
}

fn encode_frame(kind: u8, payload: &[u8]) -> Result<Vec<u8>, ExecError> {
    if payload.len() > MAX_PAYLOAD_BYTES {
        return Err(ExecError::FrameTooLarge(payload.len()));
    }
    let mut frame = vec![0; FRAME_HEADER_BYTES];
    frame[0] = kind;
    frame[LENGTH_LOW_AT] = payload.len().to_le_bytes()[0];
    frame[LENGTH_HIGH_AT] = payload.len().to_le_bytes()[1];
    frame.extend_from_slice(payload);
    Ok(frame)
}

fn option(tag: u8, value: &[u8]) -> Result<Vec<u8>, ExecError> {
    let length = u16::try_from(value.len()).map_err(|_| ExecError::OptionTooLarge(value.len()))?;
    let mut encoded = vec![tag];
    encoded.extend_from_slice(&length.to_le_bytes());
    encoded.extend_from_slice(value);
    Ok(encoded)
}

fn open_payload(file: &str, args: &[String], user: &str) -> Result<Vec<u8>, ExecError> {
    let mut payload = PROTOCOL_VERSION.to_le_bytes().to_vec();
    payload.extend_from_slice(&[0; SIZE_BYTES]);
    for argument in std::iter::once(file).chain(args.iter().map(String::as_str)) {
        payload.extend(option(OPTION_ARGUMENT | OPTION_CRITICAL, argument.as_bytes())?);
    }
    payload.extend(option(OPTION_PIPES | OPTION_CRITICAL, &[])?);
    let critical = if ROOT_USERS.contains(&user) { 0 } else { OPTION_CRITICAL };
    payload.extend(option(OPTION_USER | critical, user.as_bytes())?);
    Ok(payload)
}

fn push_tail(tail: &mut Vec<u8>, bytes: &[u8]) {
    tail.extend_from_slice(bytes);
    let excess = tail.len().saturating_sub(OUTPUT_TAIL_BYTES);
    tail.drain(..excess);
}

struct FrameReader<R> {
    reader: R,
    buffer: Vec<u8>,
    deadline: Instant,
}

impl<R: SessionReader> FrameReader<R> {
    fn parse(&mut self) -> Option<Frame> {
        if self.buffer.len() < FRAME_HEADER_BYTES {
            return None;
        }
        let length =
            usize::from(self.buffer[LENGTH_LOW_AT]) | (usize::from(self.buffer[LENGTH_HIGH_AT]) << u8::BITS);
        let end = FRAME_HEADER_BYTES + length;
        if self.buffer.len() < end {
            return None;
        }
        let frame = Frame { kind: self.buffer[0], payload: self.buffer[FRAME_HEADER_BYTES..end].to_vec() };
        self.buffer.drain(..end);
        Some(frame)
    }

    fn next(&mut self) -> Result<Option<Frame>, VsockError> {
        loop {
            if let Some(frame) = self.parse() {
                return Ok(Some(frame));
            }
            match self.reader.read_chunk(self.deadline)? {
                Some(chunk) => self.buffer.extend_from_slice(&chunk),
                None => return Ok(None),
            }
        }
    }
}

fn connect_with_retry(remote: &Remote, timeout: Duration) -> Result<VsockStream, ExecError> {
    let deadline = Instant::now() + timeout;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(ExecError::NoServer);
        }
        match VsockStream::connect(remote, TERMINAL_PORT, left) {
            Ok(stream) => return Ok(stream),
            Err(VsockError::Refused(_)) => thread::sleep(CONNECT_RETRY.min(left)),
            Err(VsockError::TimedOut) => return Err(ExecError::NoServer),
            Err(other) => return Err(ExecError::Lost(other)),
        }
    }
}

fn expect_opened<R: SessionReader>(frames: &mut FrameReader<R>) -> Result<(), ExecError> {
    let frame = frames.next().map_err(ExecError::Lost)?.ok_or(ExecError::ClosedEarly)?;
    match frame.kind {
        FRAME_ERROR => Err(ExecError::Remote(String::from_utf8_lossy(&frame.payload).into_owned())),
        FRAME_OPENED if frame.payload.len() >= OPENED_BYTES => Ok(()),
        other => Err(ExecError::Protocol(format!("frame type {other} where OPENED was expected"))),
    }
}

fn exit_code_of(payload: &[u8]) -> Result<Option<i32>, ExecError> {
    if payload.len() < EXIT_PAYLOAD_BYTES {
        return Err(ExecError::Protocol(format!("an EXIT frame of {} bytes", payload.len())));
    }
    match payload[0] {
        EXIT_HOW_CODE => Ok(Some(i32::from(payload[1]))),
        EXIT_HOW_SIGNAL => Ok(None),
        how => Err(ExecError::Protocol(format!("EXIT with how {how}"))),
    }
}

fn collect<R: SessionReader>(
    frames: &mut FrameReader<R>,
    on_stdout: &mut dyn FnMut(&[u8]),
    on_stderr: &mut dyn FnMut(&[u8]),
) -> Result<ExecOutcome, ExecError> {
    let mut outcome = ExecOutcome::default();
    while let Some(frame) = frames.next().map_err(ExecError::Lost)? {
        match frame.kind {
            FRAME_DATA => {
                on_stdout(&frame.payload);
                push_tail(&mut outcome.stdout, &frame.payload);
            }
            FRAME_STDERR => {
                on_stderr(&frame.payload);
                push_tail(&mut outcome.stderr, &frame.payload);
            }
            FRAME_ERROR => {
                return Err(ExecError::Remote(String::from_utf8_lossy(&frame.payload).into_owned()));
            }
            FRAME_EXIT => {
                outcome.exit_code = exit_code_of(&frame.payload)?;
                return Ok(outcome);
            }
            _ => {}
        }
    }
    Err(ExecError::Truncated)
}

fn run_session<R: SessionReader, W: SessionWriter>(
    reader: R,
    writer: &W,
    request: &ExecRequest<'_>,
    on_stdout: &mut dyn FnMut(&[u8]),
    on_stderr: &mut dyn FnMut(&[u8]),
) -> Result<ExecOutcome, ExecError> {
    let deadline = Instant::now() + request.session_timeout;
    let open = encode_frame(FRAME_OPEN, &open_payload(request.file, request.args, request.user)?)?;
    writer.write_all_bytes(&open, deadline).map_err(ExecError::Lost)?;
    let mut frames = FrameReader { reader, buffer: Vec::new(), deadline };
    expect_opened(&mut frames)?;
    let eof = encode_frame(FRAME_EOF, &[])?;
    let _ = writer.write_all_bytes(&eof, deadline);
    collect(&mut frames, on_stdout, on_stderr)
}

pub fn exec(
    remote: &Remote,
    request: &ExecRequest<'_>,
    on_stdout: &mut dyn FnMut(&[u8]),
    on_stderr: &mut dyn FnMut(&[u8]),
) -> Result<ExecOutcome, ExecError> {
    if request.file.is_empty() {
        return Err(ExecError::EmptyProgram);
    }
    let stream = connect_with_retry(remote, request.connect_timeout)?;
    let writer = stream.writer();
    run_session(stream, &writer, request, on_stdout, on_stderr)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_carries_its_type_and_a_little_endian_length() {
        let frame = encode_frame(FRAME_DATA, &[7; 300]).unwrap();
        assert_eq!(&frame[..FRAME_HEADER_BYTES], &[FRAME_DATA, 0, 44, 1]);
        assert_eq!(frame.len(), FRAME_HEADER_BYTES + 300);
    }

    #[test]
    fn a_payload_beyond_what_the_length_field_holds_is_refused() {
        assert!(matches!(
            encode_frame(FRAME_DATA, &vec![0; MAX_PAYLOAD_BYTES + 1]),
            Err(ExecError::FrameTooLarge(_))
        ));
    }

    #[test]
    fn the_open_payload_lists_the_program_then_its_arguments_then_pipes_and_the_user() {
        let payload = open_payload("/bin/cat", &["/run/kw-base".to_owned()], "root").unwrap();
        assert_eq!(&payload[..2], &PROTOCOL_VERSION.to_le_bytes());
        let first = 2 + SIZE_BYTES;
        assert_eq!(payload[first], OPTION_ARGUMENT | OPTION_CRITICAL);
        assert_eq!(&payload[first + 3..first + 3 + 8], b"/bin/cat");
        let tail = &payload[payload.len() - 7..];
        assert_eq!(tail[0], OPTION_USER);
        assert_eq!(&tail[3..], b"root");
    }

    #[test]
    fn a_user_other_than_root_makes_the_user_option_critical() {
        let payload = open_payload("/bin/id", &[], "alice").unwrap();
        let at = payload.len() - 3 - 5;
        assert_eq!(payload[at], OPTION_USER | OPTION_CRITICAL);
    }

    #[test]
    fn an_exit_frame_names_a_code_or_a_signal() {
        assert_eq!(exit_code_of(&[EXIT_HOW_CODE, 3, 0]).unwrap(), Some(3));
        assert_eq!(exit_code_of(&[EXIT_HOW_SIGNAL, 9, 0]).unwrap(), None);
        assert!(exit_code_of(&[0]).is_err());
    }

    #[test]
    fn an_option_value_beyond_the_length_field_is_refused() {
        let long = "x".repeat(usize::from(u16::MAX) + 1);
        assert!(matches!(open_payload("/bin/true", &[long], "root"), Err(ExecError::OptionTooLarge(_))));
    }

    #[test]
    fn captured_output_keeps_only_its_tail() {
        let mut tail = Vec::new();
        push_tail(&mut tail, &vec![1; OUTPUT_TAIL_BYTES]);
        push_tail(&mut tail, &[2, 3]);
        assert_eq!(tail.len(), OUTPUT_TAIL_BYTES);
        assert_eq!(&tail[tail.len() - 2..], [2, 3]);
        assert_eq!(tail[0], 1);
    }

    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex, PoisonError};

    use crate::events::event_channel;
    use crate::interrupts::Interrupts;

    const FAKE_PROGRAM: &str = "ls";
    const FAKE_ARGUMENT: &str = "-l";
    const OPENED_PAYLOAD: [u8; OPENED_BYTES] = [0; OPENED_BYTES];
    const SESSION: Duration = Duration::from_secs(5);

    #[derive(Debug, Clone, Default)]
    struct Wire {
        writes: Arc<Mutex<Vec<Vec<u8>>>>,
        writes_when_read: Arc<Mutex<Vec<usize>>>,
        fail_from_write: Arc<Mutex<Option<usize>>>,
    }

    struct FakeReader {
        wire: Wire,
        script: VecDeque<Result<Option<Vec<u8>>, VsockError>>,
    }

    impl SessionReader for FakeReader {
        fn read_chunk(&mut self, _: Instant) -> Result<Option<Vec<u8>>, VsockError> {
            let seen = self.wire.writes.lock().unwrap_or_else(PoisonError::into_inner).len();
            self.wire.writes_when_read.lock().unwrap_or_else(PoisonError::into_inner).push(seen);
            self.script.pop_front().unwrap_or(Ok(None))
        }
    }

    impl SessionWriter for Wire {
        fn write_all_bytes(&self, bytes: &[u8], _: Instant) -> Result<(), VsockError> {
            let mut writes = self.writes.lock().unwrap_or_else(PoisonError::into_inner);
            let failing = *self.fail_from_write.lock().unwrap_or_else(PoisonError::into_inner);
            if failing.is_some_and(|index| writes.len() >= index) {
                return Err(VsockError::Reset);
            }
            writes.push(bytes.to_vec());
            Ok(())
        }

        fn close(&self) {}
    }

    fn frame(kind: u8, payload: &[u8]) -> Result<Option<Vec<u8>>, VsockError> {
        encode_frame(kind, payload).map(Some).map_err(|_| VsockError::Gone)
    }

    fn session(
        script: Vec<Result<Option<Vec<u8>>, VsockError>>,
        wire: &Wire,
    ) -> (Result<ExecOutcome, ExecError>, Vec<u8>, Vec<u8>) {
        let args = [FAKE_ARGUMENT.to_owned()];
        let request = ExecRequest {
            file: FAKE_PROGRAM,
            args: &args,
            user: "",
            connect_timeout: SESSION,
            session_timeout: SESSION,
        };
        let reader = FakeReader { wire: wire.clone(), script: script.into() };
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let outcome =
            run_session(reader, wire, &request, &mut |bytes| out.extend_from_slice(bytes), &mut |bytes| {
                err.extend_from_slice(bytes);
            });
        (outcome, out, err)
    }

    fn written(wire: &Wire) -> Vec<Vec<u8>> {
        wire.writes.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    #[test]
    fn the_session_opens_with_the_documented_bytes_and_closes_its_input_only_after_the_opened_frame() {
        let wire = Wire::default();
        let script = vec![frame(FRAME_OPENED, &OPENED_PAYLOAD), frame(FRAME_EXIT, &[EXIT_HOW_CODE, 0, 0])];
        let (outcome, ..) = session(script, &wire);
        assert!(outcome.is_ok());
        let open = [
            vec![FRAME_OPEN, 0, 26, 0],
            vec![1, 0],
            vec![0; SIZE_BYTES],
            vec![0x83, 2, 0],
            b"ls".to_vec(),
            vec![0x83, 2, 0],
            b"-l".to_vec(),
            vec![0x85, 0, 0],
            vec![0x07, 0, 0],
        ]
        .concat();
        assert_eq!(written(&wire), [open, vec![FRAME_EOF, 0, 0, 0]]);
        assert_eq!(*wire.writes_when_read.lock().unwrap(), [1, 2]);
    }

    #[test]
    fn the_session_talks_to_the_terminal_server_on_port_1022() {
        assert_eq!(TERMINAL_PORT, 1022);
    }

    #[test]
    fn output_and_the_exit_code_come_back() {
        let script = vec![
            frame(FRAME_OPENED, &OPENED_PAYLOAD),
            frame(FRAME_DATA, b"hello "),
            frame(FRAME_DATA, b"world"),
            frame(FRAME_STDERR, b"warning"),
            frame(FRAME_EXIT, &[EXIT_HOW_CODE, 3, 0]),
        ];
        let (outcome, ..) = session(script, &Wire::default());
        let outcome = outcome.unwrap();
        assert_eq!(outcome.stdout, b"hello world");
        assert_eq!(outcome.stderr, b"warning");
        assert_eq!(outcome.exit_code, Some(3));
    }

    #[test]
    fn a_program_killed_by_a_signal_has_no_exit_code() {
        let script = vec![frame(FRAME_OPENED, &OPENED_PAYLOAD), frame(FRAME_EXIT, &[EXIT_HOW_SIGNAL, 9, 0])];
        assert_eq!(session(script, &Wire::default()).0.unwrap().exit_code, None);
    }

    #[test]
    fn output_is_streamed_to_the_callbacks_as_it_arrives() {
        let script = vec![
            frame(FRAME_OPENED, &OPENED_PAYLOAD),
            frame(FRAME_DATA, b"one"),
            frame(FRAME_STDERR, b"two"),
            frame(FRAME_DATA, b"three"),
            frame(FRAME_EXIT, &[EXIT_HOW_CODE, 0, 0]),
        ];
        let (_, out, err) = session(script, &Wire::default());
        assert_eq!((out, err), (b"onethree".to_vec(), b"two".to_vec()));
    }

    #[test]
    fn an_error_frame_is_reported_with_its_text_before_and_after_the_program_started() {
        let refused = vec![frame(FRAME_ERROR, b"no such file")];
        assert!(
            matches!(session(refused, &Wire::default()).0, Err(ExecError::Remote(text)) if text == "no such file")
        );
        let midway = vec![frame(FRAME_OPENED, &OPENED_PAYLOAD), frame(FRAME_ERROR, b"it broke")];
        assert!(
            matches!(session(midway, &Wire::default()).0, Err(ExecError::Remote(text)) if text == "it broke")
        );
    }

    #[test]
    fn a_session_that_ends_before_the_exit_frame_is_lost() {
        let ended = vec![frame(FRAME_OPENED, &OPENED_PAYLOAD), frame(FRAME_DATA, b"partial"), Ok(None)];
        assert!(matches!(session(ended, &Wire::default()).0, Err(ExecError::Truncated)));
        let reset = vec![frame(FRAME_OPENED, &OPENED_PAYLOAD), Err(VsockError::Reset)];
        assert!(matches!(session(reset, &Wire::default()).0, Err(ExecError::Lost(VsockError::Reset))));
        assert!(matches!(session(vec![Ok(None)], &Wire::default()).0, Err(ExecError::ClosedEarly)));
    }

    #[test]
    fn an_empty_program_is_refused_before_anything_connects() {
        let (remote, _events) = event_channel(Arc::new(Interrupts::default()));
        let request =
            ExecRequest { file: "", args: &[], user: "", connect_timeout: SESSION, session_timeout: SESSION };
        assert!(matches!(exec(&remote, &request, &mut |_| {}, &mut |_| {}), Err(ExecError::EmptyProgram)));
    }

    #[test]
    fn a_program_that_is_gone_before_its_input_closes_still_returns_its_result() {
        let wire = Wire::default();
        *wire.fail_from_write.lock().unwrap() = Some(1);
        let script = vec![
            frame(FRAME_OPENED, &OPENED_PAYLOAD),
            frame(FRAME_DATA, b"done"),
            frame(FRAME_EXIT, &[EXIT_HOW_CODE, 0, 0]),
        ];
        let outcome = session(script, &wire).0.unwrap();
        assert_eq!((outcome.stdout, outcome.exit_code), (b"done".to_vec(), Some(0)));
        assert_eq!(written(&wire).len(), 1);
    }

    #[test]
    fn a_session_whose_open_cannot_be_written_is_lost() {
        let wire = Wire::default();
        *wire.fail_from_write.lock().unwrap() = Some(0);
        assert!(matches!(session(Vec::new(), &wire).0, Err(ExecError::Lost(VsockError::Reset))));
    }
}
