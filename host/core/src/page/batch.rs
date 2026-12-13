#[derive(Debug, Default)]
pub struct OutputBatch {
    chunks: Vec<Vec<u8>>,
    scheduled: bool,
}

impl OutputBatch {
    pub fn push(&mut self, bytes: Vec<u8>) -> bool {
        self.chunks.push(bytes);
        !std::mem::replace(&mut self.scheduled, true)
    }

    pub fn take(&mut self) -> Option<Vec<u8>> {
        self.scheduled = false;
        if self.chunks.is_empty() {
            return None;
        }
        Some(std::mem::take(&mut self.chunks).concat())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_of_one_turn_leave_as_one_message_and_only_the_first_asks_for_a_flush() {
        let mut output = OutputBatch::default();
        assert!(output.push(vec![1, 2]));
        assert!(!output.push(vec![3]));
        assert_eq!(output.take(), Some(vec![1, 2, 3]));
        assert_eq!(output.take(), None);
    }

    #[test]
    fn after_a_flush_the_next_write_asks_for_another() {
        let mut output = OutputBatch::default();
        output.push(vec![1]);
        output.take();
        assert!(output.push(vec![2]));
    }
}
