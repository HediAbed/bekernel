const QUERY_START: char = '?';
const FRAGMENT_START: char = '#';
const QUERY_SEPARATOR: char = '&';
const QUERY_ASSIGN: char = '=';
const SECURE_SCHEME: &str = "https:";
const SECURE_SOCKET: &str = "wss:";
const PLAIN_SOCKET: &str = "ws:";
const SCHEME_END: char = ':';
const MIN_CPUS: u32 = 1;
const MAX_CPUS: u32 = 4;
const THREADS_PER_CPU: u32 = 2;

#[must_use]
pub fn has_parameter(location: &str, name: &str) -> bool {
    let Some((_, query)) = location.split_once(QUERY_START) else { return false };
    let query = query.split_once(FRAGMENT_START).map_or(query, |(query, _)| query);
    query.split(QUERY_SEPARATOR).any(|pair| pair.split(QUERY_ASSIGN).next() == Some(name))
}

#[must_use]
pub fn socket_url(resolved: &str) -> String {
    if let Some(rest) = resolved.strip_prefix(SECURE_SCHEME) {
        return format!("{SECURE_SOCKET}{rest}");
    }
    match resolved.split_once(SCHEME_END) {
        Some((_, rest)) => format!("{PLAIN_SOCKET}{rest}"),
        None => resolved.to_owned(),
    }
}

#[must_use]
pub fn cpu_count(hardware_threads: u32) -> u32 {
    (hardware_threads / THREADS_PER_CPU).clamp(MIN_CPUS, MAX_CPUS)
}

fn present(value: Option<&str>) -> Option<&str> {
    value.filter(|text| !text.is_empty())
}

#[must_use]
pub fn expected_length(decoded: Option<&str>, encoding: Option<&str>, length: Option<&str>) -> u64 {
    let text = present(decoded).or_else(|| if present(encoding).is_some() { None } else { present(length) });
    text.and_then(|text| text.trim().parse::<u64>().ok()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_parameter_is_found_with_or_without_a_value_and_only_in_the_query() {
        assert!(has_parameter("http://h/?console", "console"));
        assert!(has_parameter("http://h/?a=1&console=1#top", "console"));
        assert!(!has_parameter("http://h/#console", "console"));
        assert!(!has_parameter("http://h/?consoles", "console"));
        assert!(!has_parameter("http://h/", "console"));
    }

    #[test]
    fn a_page_address_becomes_the_matching_socket_address() {
        assert_eq!(socket_url("https://h/wisp/"), "wss://h/wisp/");
        assert_eq!(socket_url("http://127.0.0.1:7/wisp/"), "ws://127.0.0.1:7/wisp/");
    }

    #[test]
    fn the_cpu_count_is_half_the_threads_between_one_and_four() {
        assert_eq!(cpu_count(0), 1);
        assert_eq!(cpu_count(3), 1);
        assert_eq!(cpu_count(6), 3);
        assert_eq!(cpu_count(64), 4);
    }

    #[test]
    fn the_expected_length_prefers_the_decoded_one_and_ignores_the_stored_one_when_encoded() {
        assert_eq!(expected_length(Some("100"), Some("gzip"), Some("40")), 100);
        assert_eq!(expected_length(None, Some("gzip"), Some("40")), 0);
        assert_eq!(expected_length(None, None, Some("40")), 40);
        assert_eq!(expected_length(Some(""), None, Some("40")), 40);
        assert_eq!(expected_length(None, None, None), 0);
        assert_eq!(expected_length(Some("x"), None, Some("40")), 0);
    }
}
