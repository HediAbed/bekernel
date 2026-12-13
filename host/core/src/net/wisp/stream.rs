use std::collections::VecDeque;

use device_net_stack::{ConnId, FlowId};

use super::protocol::{MAX_DATA_PACKET, encode_data};

pub const UDP_QUEUE: usize = 64;
pub const UDP_SOCKET_HIGH_WATER: usize = 1 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    Tcp(ConnId),
    Udp(FlowId),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamError {
    pub message: String,
    pub refused: bool,
}

impl StreamError {
    #[must_use]
    pub fn plain(message: &str) -> Self {
        Self { message: message.to_owned(), refused: false }
    }
}

#[derive(Debug)]
pub struct Stream {
    pub owner: Owner,
    pub credit: u32,
    pub buffered: usize,
    pub open: bool,
    pub scheduled: bool,
    queue: VecDeque<Vec<u8>>,
}

impl Stream {
    #[must_use]
    pub fn new(owner: Owner) -> Self {
        Self { owner, credit: 0, buffered: 0, open: false, scheduled: false, queue: VecDeque::new() }
    }

    pub fn queue_stream(&mut self, data: &[u8]) {
        self.queue.push_back(data.to_vec());
        self.buffered += data.len();
    }

    pub fn queue_datagram(&mut self, data: Vec<u8>) {
        if self.queue.len() < UDP_QUEUE {
            self.queue.push_back(data);
        }
    }

    pub fn take_datagrams(&mut self) -> Vec<Vec<u8>> {
        self.queue.drain(..).collect()
    }

    #[must_use]
    pub fn has_credit_and_data(&self) -> bool {
        !self.queue.is_empty() && self.credit > 0
    }

    pub fn next_packet(&mut self, id: u32) -> Vec<u8> {
        let mut bytes = 0;
        let mut chunks = 0;
        while let Some(chunk) = self.queue.get(chunks) {
            if bytes + chunk.len() > MAX_DATA_PACKET {
                break;
            }
            bytes += chunk.len();
            chunks += 1;
        }
        if chunks == 0 {
            bytes = self.queue.front().map_or(0, Vec::len);
            chunks = 1;
        }
        let taken: Vec<Vec<u8>> = self.queue.drain(..chunks).collect();
        self.credit -= 1;
        self.buffered -= bytes;
        encode_data(id, &taken)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::wisp::protocol::HEADER_BYTES;

    const STREAM: u32 = 3;

    #[test]
    fn queued_chunks_leave_together_up_to_the_packet_limit() {
        let mut stream = Stream::new(Owner::Tcp(1));
        stream.credit = 5;
        stream.queue_stream(&vec![1; MAX_DATA_PACKET / 2]);
        stream.queue_stream(&vec![2; MAX_DATA_PACKET / 2]);
        stream.queue_stream(&[3]);
        let first = stream.next_packet(STREAM);
        assert_eq!(first.len(), HEADER_BYTES + MAX_DATA_PACKET);
        let second = stream.next_packet(STREAM);
        assert_eq!(&second[HEADER_BYTES..], [3]);
        assert_eq!((stream.credit, stream.buffered), (3, 0));
    }

    #[test]
    fn a_chunk_larger_than_a_packet_leaves_alone_and_whole() {
        let mut stream = Stream::new(Owner::Tcp(1));
        stream.credit = 1;
        stream.queue_stream(&vec![9; MAX_DATA_PACKET + 10]);
        let packet = stream.next_packet(STREAM);
        assert_eq!(packet.len(), HEADER_BYTES + MAX_DATA_PACKET + 10);
        assert!(!stream.has_credit_and_data());
    }

    #[test]
    fn nothing_leaves_without_credit() {
        let mut stream = Stream::new(Owner::Tcp(1));
        stream.queue_stream(b"x");
        assert!(!stream.has_credit_and_data());
        stream.credit = 1;
        assert!(stream.has_credit_and_data());
    }

    #[test]
    fn datagrams_wait_in_a_bounded_queue() {
        let mut stream = Stream::new(Owner::Udp(1));
        for index in 0..UDP_QUEUE + 5 {
            stream.queue_datagram(vec![u8::try_from(index).unwrap()]);
        }
        let taken = stream.take_datagrams();
        assert_eq!(taken.len(), UDP_QUEUE);
        assert_eq!(stream.take_datagrams().len(), 0);
    }
}
