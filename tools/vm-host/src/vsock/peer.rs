use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use host_core::{Chunk, ConnectionKey, Peer, VsockError};

use super::stream::{SendWindow, VsockStream};
use crate::events::Remote;

#[derive(Debug)]
pub struct ChannelPeer {
    chunks: Sender<Chunk>,
    window: Arc<SendWindow>,
    reply: Option<Sender<Result<ConnectionKey, VsockError>>>,
}

impl ChannelPeer {
    #[must_use]
    pub fn connecting(
        chunks: Sender<Chunk>,
        window: Arc<SendWindow>,
        reply: Sender<Result<ConnectionKey, VsockError>>,
    ) -> Self {
        Self { chunks, window, reply: Some(reply) }
    }

    #[must_use]
    pub fn accepted(key: ConnectionKey, remote: Remote) -> (Self, VsockStream) {
        let (chunks, incoming): (Sender<Chunk>, Receiver<Chunk>) = channel();
        let window = Arc::new(SendWindow::default());
        let stream = VsockStream::new(key, incoming, remote, window.clone());
        (Self { chunks, window, reply: None }, stream)
    }
}

impl Peer for ChannelPeer {
    fn chunk(&mut self, chunk: Chunk) {
        let _ = self.chunks.send(chunk);
    }

    fn release(&mut self, bytes: usize) {
        self.window.release(bytes);
    }

    fn close_window(&mut self) {
        self.window.close();
    }

    fn answer(&mut self, outcome: Result<ConnectionKey, VsockError>) -> bool {
        self.reply.take().is_none_or(|reply| reply.send(outcome).is_ok())
    }
}
