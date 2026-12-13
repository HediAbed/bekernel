const MAX_INCOMPLETE_BYTES: usize = 3;

#[derive(Debug, Default)]
pub struct Utf8Stream {
    pending: Vec<u8>,
}

impl Utf8Stream {
    pub fn push(&mut self, bytes: &[u8]) -> String {
        self.pending.extend_from_slice(bytes);
        let mut text = String::new();
        let mut consumed = 0;
        loop {
            match std::str::from_utf8(&self.pending[consumed..]) {
                Ok(rest) => {
                    text.push_str(rest);
                    consumed = self.pending.len();
                    break;
                }
                Err(error) => {
                    let valid = consumed + error.valid_up_to();
                    text.push_str(&String::from_utf8_lossy(&self.pending[consumed..valid]));
                    let Some(bad) = error.error_len() else {
                        consumed = valid;
                        break;
                    };
                    text.push(char::REPLACEMENT_CHARACTER);
                    consumed = valid + bad;
                }
            }
        }
        self.pending.drain(..consumed);
        debug_assert!(self.pending.len() <= MAX_INCOMPLETE_BYTES);
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_passes_through() {
        assert_eq!(Utf8Stream::default().push(b"hello"), "hello");
    }

    #[test]
    fn a_character_split_between_two_pushes_is_joined() {
        let mut stream = Utf8Stream::default();
        let bytes = "\u{e9}".as_bytes();
        assert_eq!(stream.push(&bytes[..1]), "");
        assert_eq!(stream.push(&bytes[1..]), "\u{e9}");
    }

    #[test]
    fn invalid_bytes_become_the_replacement_character() {
        assert_eq!(Utf8Stream::default().push(&[b'a', 0xff, b'b']), "a\u{fffd}b");
    }

    #[test]
    fn a_four_byte_character_split_three_ways_is_joined() {
        let mut stream = Utf8Stream::default();
        let bytes = "\u{1f600}".as_bytes();
        assert_eq!(stream.push(&bytes[..2]), "");
        assert_eq!(stream.push(&bytes[2..3]), "");
        assert_eq!(stream.push(&bytes[3..]), "\u{1f600}");
    }
}
