const ALLOWED_CONTROLS: [u8; 2] = *b"\n\t";
const FIRST_PRINTABLE: u8 = 0x20;
const DELETE: u8 = 0x7f;

#[must_use]
pub fn printable(bytes: &[u8]) -> Vec<u8> {
    bytes
        .iter()
        .copied()
        .filter(|byte| (*byte >= FIRST_PRINTABLE && *byte != DELETE) || ALLOWED_CONTROLS.contains(byte))
        .collect()
}

#[must_use]
pub fn printable_text(text: &str) -> String {
    String::from_utf8_lossy(&printable(text.as_bytes())).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_sequences_and_other_control_bytes_are_removed_but_text_lines_and_tabs_stay() {
        let guest = b"ok\x1b]52;c;ZXZpbA==\x07\r\nnext\tcol\x00\x7f \xc3\xa9";
        assert_eq!(printable(guest), b"ok]52;c;ZXZpbA==\nnext\tcol \xc3\xa9");
    }
}
