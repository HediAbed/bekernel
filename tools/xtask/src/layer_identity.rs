const UUID_SEPARATOR: &str = "-";

pub fn format_uuid(digest: &str, group_lengths: &[usize]) -> String {
    let mut offset = 0;
    let mut groups = Vec::with_capacity(group_lengths.len());
    for length in group_lengths {
        let start = offset.min(digest.len());
        let end = (offset + length).min(digest.len());
        groups.push(digest.get(start..end).unwrap_or_default());
        offset += length;
    }
    groups.join(UUID_SEPARATOR)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GROUPS: [usize; 5] = [8, 4, 4, 4, 12];

    #[test]
    fn cuts_a_digest_into_the_groups_of_a_uuid() {
        let digest = "0123456789abcdef".repeat(4);
        assert_eq!(format_uuid(&digest, &GROUPS), "01234567-89ab-cdef-0123-456789abcdef");
    }

    #[test]
    fn a_digest_shorter_than_the_groups_gives_shorter_groups() {
        assert_eq!(format_uuid("0123456789ab", &GROUPS), "01234567-89ab---");
    }
}
