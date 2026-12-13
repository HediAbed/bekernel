pub const CLIPBOARD_PORT: u32 = 1024;
pub const MAX_CLIPBOARD_TEXT_BYTES: usize = 1024 * 1024;
const LENGTH_BYTES: usize = 4;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ClipboardError {
    #[error("the clipboard text has {bytes} bytes, the limit is {MAX_CLIPBOARD_TEXT_BYTES}")]
    TooLarge { bytes: usize },
    #[error("the text could not be sent to the desktop: {0}")]
    NotSent(crate::vsock::VsockError),
    #[error("the desktop did not confirm the text in time")]
    NotApplied,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ProtocolError {
    #[error("a frame of {0} bytes announced")]
    Oversized(usize),
    #[error("a text frame is not UTF-8")]
    NotUtf8,
    #[error("the connection did not start with an empty frame and does not belong to the clipboard service")]
    NotGreeted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Frame {
    Text(String),
    Applied,
}

pub fn encode_text_frame(text: &str) -> Result<Vec<u8>, ClipboardError> {
    let bytes = text.as_bytes();
    if bytes.len() > MAX_CLIPBOARD_TEXT_BYTES {
        return Err(ClipboardError::TooLarge { bytes: bytes.len() });
    }
    let length = u32::try_from(bytes.len()).map_err(|_| ClipboardError::TooLarge { bytes: bytes.len() })?;
    let mut frame = Vec::with_capacity(LENGTH_BYTES + bytes.len());
    frame.extend_from_slice(&length.to_le_bytes());
    frame.extend_from_slice(bytes);
    Ok(frame)
}

#[derive(Debug, Default)]
pub struct FrameDecoder {
    header: [u8; LENGTH_BYTES],
    header_filled: usize,
    payload: Option<Payload>,
}

#[derive(Debug)]
struct Payload {
    expected: usize,
    received: Vec<u8>,
}

impl FrameDecoder {
    pub fn push(&mut self, chunk: &[u8], greeted: bool) -> Result<Vec<Frame>, ProtocolError> {
        let mut frames = Vec::new();
        let mut at = 0;
        while at < chunk.len() {
            at += self.take(&chunk[at..], greeted, &mut frames)?;
        }
        Ok(frames)
    }

    fn take(&mut self, bytes: &[u8], greeted: bool, frames: &mut Vec<Frame>) -> Result<usize, ProtocolError> {
        if self.payload.is_some() {
            self.take_payload(bytes, frames)
        } else {
            self.take_header(bytes, greeted, frames)
        }
    }

    fn take_header(
        &mut self,
        bytes: &[u8],
        greeted: bool,
        frames: &mut Vec<Frame>,
    ) -> Result<usize, ProtocolError> {
        let taken = (LENGTH_BYTES - self.header_filled).min(bytes.len());
        self.header[self.header_filled..self.header_filled + taken].copy_from_slice(&bytes[..taken]);
        self.header_filled += taken;
        if self.header_filled == LENGTH_BYTES {
            self.start_payload(greeted, frames)?;
        }
        Ok(taken)
    }

    fn start_payload(&mut self, greeted: bool, frames: &mut Vec<Frame>) -> Result<(), ProtocolError> {
        let length = usize::try_from(u32::from_le_bytes(self.header)).unwrap_or(usize::MAX);
        if length > MAX_CLIPBOARD_TEXT_BYTES {
            return Err(ProtocolError::Oversized(length));
        }
        self.header_filled = 0;
        if length == 0 {
            frames.push(Frame::Applied);
            return Ok(());
        }
        if !greeted {
            return Err(ProtocolError::NotGreeted);
        }
        self.payload = Some(Payload { expected: length, received: Vec::new() });
        Ok(())
    }

    fn take_payload(&mut self, bytes: &[u8], frames: &mut Vec<Frame>) -> Result<usize, ProtocolError> {
        let Some(payload) = self.payload.as_mut() else { return Ok(0) };
        let taken = (payload.expected - payload.received.len()).min(bytes.len());
        payload.received.extend_from_slice(&bytes[..taken]);
        if payload.received.len() == payload.expected
            && let Some(complete) = self.payload.take()
        {
            let text = String::from_utf8(complete.received).map_err(|_| ProtocolError::NotUtf8)?;
            frames.push(Frame::Text(text));
        }
        Ok(taken)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VECTORS: &str = include_str!("../../../../tests/vectors/clipboard-frames.json");
    const HELLO: &str = "héllo, 日本語";

    fn decoded(chunks: &[&[u8]], greeted: bool) -> Result<Vec<Frame>, ProtocolError> {
        let mut decoder = FrameDecoder::default();
        let mut frames = Vec::new();
        for chunk in chunks {
            frames.extend(decoder.push(chunk, greeted)?);
        }
        Ok(frames)
    }

    fn bytes_of(hex: &str) -> Vec<u8> {
        (0..hex.len()).step_by(2).map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap()).collect()
    }

    fn expected_frames(case: &serde_json::Value) -> Vec<Frame> {
        case["frames"]
            .as_array()
            .unwrap()
            .iter()
            .map(|frame| match frame["kind"].as_str().unwrap() {
                "applied" => Frame::Applied,
                _ => Frame::Text(frame["text"].as_str().unwrap().to_owned()),
            })
            .collect()
    }

    #[test]
    fn the_vectors_decode_to_the_frames_and_errors_they_name() {
        let vectors: serde_json::Value = serde_json::from_str(VECTORS).unwrap();
        for case in vectors["decode"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let stream = bytes_of(case["hex"].as_str().unwrap());
            let chunk =
                usize::try_from(case["chunk"].as_u64().unwrap_or(u64::try_from(stream.len()).unwrap()))
                    .unwrap();
            let chunks: Vec<&[u8]> = stream.chunks(chunk.max(1)).collect();
            let result = decoded(&chunks, true);
            match case["error"].as_str() {
                None => assert_eq!(result.as_ref().unwrap(), &expected_frames(case), "{name}"),
                Some("oversized") => assert!(matches!(result, Err(ProtocolError::Oversized(_))), "{name}"),
                Some("not_utf8") => assert_eq!(result, Err(ProtocolError::NotUtf8), "{name}"),
                Some(other) => panic!("{name}: unknown error {other}"),
            }
        }
    }

    #[test]
    fn the_vectors_encode_to_the_bytes_they_name() {
        let vectors: serde_json::Value = serde_json::from_str(VECTORS).unwrap();
        for case in vectors["encode"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let text = case["text"].as_str().unwrap();
            assert_eq!(encode_text_frame(text).unwrap(), bytes_of(case["hex"].as_str().unwrap()), "{name}");
        }
        let limit = usize::try_from(vectors["limit"].as_u64().unwrap()).unwrap();
        assert_eq!(limit, MAX_CLIPBOARD_TEXT_BYTES);
    }

    #[test]
    fn text_at_the_limit_is_encoded_and_one_byte_more_is_refused() {
        assert!(encode_text_frame(&"a".repeat(MAX_CLIPBOARD_TEXT_BYTES)).is_ok());
        assert_eq!(
            encode_text_frame(&"a".repeat(MAX_CLIPBOARD_TEXT_BYTES + 1)),
            Err(ClipboardError::TooLarge { bytes: MAX_CLIPBOARD_TEXT_BYTES + 1 })
        );
    }

    #[test]
    fn frames_split_at_every_byte_and_frames_run_together_both_decode() {
        let mut stream = encode_text_frame(HELLO).unwrap();
        stream.extend([0, 0, 0, 0]);
        stream.extend(encode_text_frame("second").unwrap());
        let single: Vec<&[u8]> = stream.chunks(1).collect();
        let expected = [Frame::Text(HELLO.to_owned()), Frame::Applied, Frame::Text("second".to_owned())];
        assert_eq!(decoded(&single, true).unwrap(), expected);
        assert_eq!(decoded(&[&stream], true).unwrap(), expected);
    }

    #[test]
    fn before_the_greeting_only_the_empty_frame_is_taken_and_nothing_is_reserved_for_a_text() {
        let mut decoder = FrameDecoder::default();
        let announced = u32::try_from(MAX_CLIPBOARD_TEXT_BYTES).unwrap().to_le_bytes();
        assert_eq!(decoder.push(&announced, false), Err(ProtocolError::NotGreeted));
        assert!(decoder.payload.is_none());
        assert_eq!(decoded(&[&[0, 0, 0, 0]], false).unwrap(), [Frame::Applied]);
    }

    #[test]
    fn a_payload_buffer_grows_with_the_bytes_that_arrived() {
        let mut decoder = FrameDecoder::default();
        let announced = u32::try_from(MAX_CLIPBOARD_TEXT_BYTES).unwrap().to_le_bytes();
        decoder.push(&announced, true).unwrap();
        decoder.push(b"abc", true).unwrap();
        let payload = decoder.payload.as_ref().unwrap();
        assert!(payload.received.capacity() < MAX_CLIPBOARD_TEXT_BYTES);
        assert_eq!(payload.received, b"abc");
    }
}
