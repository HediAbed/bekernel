use std::collections::VecDeque;

use thiserror::Error;

use crate::wire::sub;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("{wanted} more bytes exceed the queue limit of {limit}")]
pub struct QueueFull {
    pub wanted: usize,
    pub limit: usize,
}

#[derive(Debug, Clone, Default)]
pub struct ByteQueue {
    bytes: VecDeque<u8>,
}

impl ByteQueue {
    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn push(&mut self, data: &[u8], limit: usize) -> Result<(), QueueFull> {
        let full = QueueFull { wanted: data.len(), limit };
        if self.bytes.len().saturating_add(data.len()) > limit {
            return Err(full);
        }
        self.bytes.try_reserve(data.len()).map_err(|_| full)?;
        self.bytes.extend(data);
        Ok(())
    }

    pub fn drop_front(&mut self, count: usize) {
        self.bytes.drain(..count.min(self.bytes.len()));
    }

    pub fn range(&self, offset: usize, length: usize) -> Vec<u8> {
        let (front, back) = self.bytes.as_slices();
        let from_front = sub(front, offset, offset.saturating_add(length));
        let back_offset = offset.saturating_sub(front.len());
        let wanted = length.saturating_sub(from_front.len());
        let from_back = sub(back, back_offset, back_offset.saturating_add(wanted));
        [from_front, from_back].concat()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMIT: usize = 8;

    #[test]
    fn reads_a_window_after_dropping_the_front() {
        let mut queue = ByteQueue::default();
        queue.push(&[1, 2, 3], LIMIT).unwrap();
        queue.push(&[], LIMIT).unwrap();
        queue.push(&[4, 5], LIMIT).unwrap();
        queue.drop_front(2);
        assert_eq!(queue.len(), 3);
        assert_eq!(queue.range(1, 2), [4, 5]);
        assert_eq!(queue.range(2, 9), [5]);
    }

    #[test]
    fn dropping_more_than_held_empties_the_queue() {
        let mut queue = ByteQueue::default();
        queue.push(&[1], LIMIT).unwrap();
        queue.drop_front(5);
        assert_eq!(queue.len(), 0);
    }

    #[test]
    fn refuses_what_would_pass_the_limit_and_keeps_what_it_holds() {
        let mut queue = ByteQueue::default();
        queue.push(&[1; LIMIT - 1], LIMIT).unwrap();
        assert_eq!(queue.push(&[2, 3], LIMIT), Err(QueueFull { wanted: 2, limit: LIMIT }));
        assert_eq!(queue.len(), LIMIT - 1);
        queue.push(&[2], LIMIT).unwrap();
        assert_eq!(queue.len(), LIMIT);
    }
}
