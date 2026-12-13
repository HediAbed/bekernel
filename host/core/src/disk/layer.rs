use crate::bytes::u32_at;

pub const LAYER_HEAD_BYTES: u64 = 65536;
const SUPERBLOCK_AT: usize = 1024;
const SUPERBLOCK_MIN_BYTES: usize = 136;
const EROFS_MAGIC: u32 = 0xe0f5_e1e2;
const LABEL_AT: usize = SUPERBLOCK_AT + 64;
const LABEL_BYTES: usize = 16;
const EXPECTED_LABEL: &str = "kwroot";

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0} is not an erofs image")]
pub struct NotErofs(pub String);

fn label_of(head: &[u8]) -> String {
    let field = &head[LABEL_AT..LABEL_AT + LABEL_BYTES];
    let end = field.iter().position(|byte| *byte == 0).unwrap_or(field.len());
    String::from_utf8_lossy(&field[..end]).into_owned()
}

pub fn verify_layer_head(head: &[u8], name: &str, log: &mut dyn FnMut(&str)) -> Result<(), NotErofs> {
    let known =
        head.len() >= SUPERBLOCK_AT + SUPERBLOCK_MIN_BYTES && u32_at(head, SUPERBLOCK_AT) == EROFS_MAGIC;
    if !known {
        return Err(NotErofs(name.to_owned()));
    }
    let label = label_of(head);
    if label != EXPECTED_LABEL {
        log(&format!(
            "[host] layer: {name} is labelled \"{label}\", not \"{EXPECTED_LABEL}\": the base initramfs will not find it"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(label: &[u8]) -> Vec<u8> {
        let mut image = vec![0; 4096];
        image[SUPERBLOCK_AT..SUPERBLOCK_AT + 4].copy_from_slice(&EROFS_MAGIC.to_le_bytes());
        image[LABEL_AT..LABEL_AT + label.len()].copy_from_slice(label);
        image
    }

    #[test]
    fn a_head_without_the_erofs_magic_or_too_short_is_refused_by_name() {
        assert_eq!(
            verify_layer_head(&[0; 4096], "a.erofs", &mut |_| {}),
            Err(NotErofs("a.erofs".to_owned()))
        );
        assert!(verify_layer_head(&image(b"kwroot")[..SUPERBLOCK_AT + 8], "b", &mut |_| {}).is_err());
    }

    #[test]
    fn the_expected_label_is_accepted_without_a_note() {
        let mut notes = Vec::new();
        verify_layer_head(&image(EXPECTED_LABEL.as_bytes()), "c", &mut |note| notes.push(note.to_owned()))
            .unwrap();
        assert_eq!(notes, Vec::<String>::new());
    }

    #[test]
    fn another_label_is_accepted_and_reported_with_the_name_of_the_layer() {
        let mut notes = Vec::new();
        verify_layer_head(&image(b"other"), "/image/d.erofs", &mut |note| notes.push(note.to_owned()))
            .unwrap();
        assert_eq!(notes.len(), 1);
        assert!(notes[0].contains("/image/d.erofs") && notes[0].contains("\"other\""));
    }

    #[test]
    fn a_label_that_fills_its_field_is_read_whole() {
        let full = [b'x'; LABEL_BYTES];
        let mut notes = Vec::new();
        verify_layer_head(&image(&full), "e", &mut |note| notes.push(note.to_owned())).unwrap();
        assert!(notes[0].contains(&"x".repeat(LABEL_BYTES)));
    }
}
