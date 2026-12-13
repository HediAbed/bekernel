const WILDCARD: &str = "*";
const WEAK_PREFIX: &str = "W/";
const LIST_SEPARATOR: char = ',';

#[must_use]
pub fn format(length: u64, modified_nanos: u128) -> String {
    format!("\"{length:x}-{modified_nanos:x}\"")
}

#[must_use]
pub fn matches_any(if_none_match: &str, entity_tag: &str) -> bool {
    if_none_match.split(LIST_SEPARATOR).map(str::trim).any(|candidate| {
        candidate == WILDCARD || candidate.strip_prefix(WEAK_PREFIX).unwrap_or(candidate) == entity_tag
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_changes_with_length_or_modification_time() {
        let base = format(100, 5);
        assert_ne!(base, format(101, 5));
        assert_ne!(base, format(100, 6));
        assert_eq!(base, format(100, 5));
        assert!(base.starts_with('"') && base.ends_with('"'));
    }

    #[test]
    fn exact_weak_list_and_wildcard_candidates_match() {
        let tag = format(64, 255);
        assert!(matches_any(&tag, &tag));
        assert!(matches_any(&format!("W/{tag}"), &tag));
        assert!(matches_any(&format!("\"other\", {tag}"), &tag));
        assert!(matches_any("*", &tag));
    }

    #[test]
    fn other_tags_do_not_match() {
        let tag = format(64, 255);
        assert!(!matches_any("\"other\"", &tag));
        assert!(!matches_any("", &tag));
        assert!(!matches_any(&tag[1..], &tag));
    }
}
