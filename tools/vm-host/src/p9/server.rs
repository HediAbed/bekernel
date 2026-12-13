use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::session::{Export, Session};
use super::wire::read_frame;
use crate::log::Logger;

pub fn serve(mut stream: impl std::io::Read + Write, exports: Arc<Vec<Export>>, log: &Logger) {
    let mut session = Session::new(exports);
    loop {
        match read_frame(&mut stream, session.message_limit()) {
            Ok(Some(frame)) => {
                let reply = session.respond(&frame);
                if stream.write_all(&reply).is_err() {
                    return;
                }
            }
            Ok(None) => return,
            Err(error) => {
                log.line(&format!("[9p] connection closed: {error}"));
                return;
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct ConnectionLimit {
    live: Arc<AtomicUsize>,
    maximum: usize,
}

#[derive(Debug)]
pub struct Admission {
    live: Arc<AtomicUsize>,
}

impl ConnectionLimit {
    #[must_use]
    pub fn new(maximum: usize) -> Self {
        Self { live: Arc::default(), maximum }
    }

    #[must_use]
    pub fn admit(&self) -> Option<Admission> {
        let admitted = self
            .live
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |live| (live < self.maximum).then_some(live + 1))
            .is_ok();
        admitted.then(|| Admission { live: self.live.clone() })
    }
}

impl Drop for Admission {
    fn drop(&mut self) {
        self.live.fetch_sub(1, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connections_beyond_the_limit_are_refused_until_one_ends() {
        let limit = ConnectionLimit::new(2);
        let first = limit.admit().unwrap();
        let _second = limit.admit().unwrap();
        assert!(limit.admit().is_none());
        drop(first);
        assert!(limit.admit().is_some());
    }

    struct Duplex {
        input: std::io::Cursor<Vec<u8>>,
        output: Vec<u8>,
    }

    impl std::io::Read for Duplex {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            self.input.read(buffer)
        }
    }

    impl Write for Duplex {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.output.write(bytes)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_connection_answers_each_request_in_order_until_the_guest_closes_it() {
        let mut writer = super::super::wire::Writer::new();
        writer.u32(8192).text("9P2000.L");
        let version = writer.finish(super::super::message::TVERSION, 1);
        let mut flush = super::super::wire::Writer::new();
        flush.u16(1);
        let flush = flush.finish(super::super::message::TFLUSH, 2);
        let input = std::io::Cursor::new([version, flush].concat());
        let mut duplex = Duplex { input, output: Vec::new() };
        serve(&mut duplex, Arc::new(Vec::new()), &Logger::new(|_| {}));
        let first_size = usize::try_from(u32::from_le_bytes(duplex.output[..4].try_into().unwrap())).unwrap();
        assert_eq!(duplex.output[4], super::super::message::RVERSION);
        assert_eq!(duplex.output[first_size + 4], super::super::message::RFLUSH);
    }
}
