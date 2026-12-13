use std::net::IpAddr;

const MAX_HOST_BYTES: usize = 253;
const MAX_LABEL_BYTES: usize = 63;
const LABEL_SEPARATOR: char = '.';
const LABEL_HYPHEN: char = '-';

#[must_use]
pub fn is_valid(host: &str) -> bool {
    host.len() <= MAX_HOST_BYTES && (host.parse::<IpAddr>().is_ok() || is_domain_name(host))
}

fn is_domain_name(host: &str) -> bool {
    let mut labels = host.split(LABEL_SEPARATOR);
    let all_labels_valid = labels.clone().all(is_label);
    let last_is_numeric =
        labels.next_back().is_some_and(|label| label.bytes().all(|byte| byte.is_ascii_digit()));
    all_labels_valid && !last_is_numeric
}

fn is_label(label: &str) -> bool {
    !label.is_empty()
        && label.len() <= MAX_LABEL_BYTES
        && label.bytes().all(|byte| byte.is_ascii_alphanumeric() || char::from(byte) == LABEL_HYPHEN)
        && !label.starts_with(LABEL_HYPHEN)
        && !label.ends_with(LABEL_HYPHEN)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ip_literals_and_ordinary_names_are_valid() {
        for host in [
            "127.0.0.1",
            "8.8.8.8",
            "::1",
            "2606:4700:4700::1111",
            "::ffff:10.0.0.1",
            "example.com",
            "Example.COM",
            "a",
            "xn--bcher-kva.example",
            "my-host.sub-domain.example.org",
            "1host.example",
            "localhost",
        ] {
            assert!(is_valid(host), "{host}");
        }
    }

    #[test]
    fn empty_and_malformed_labels_are_rejected() {
        for host in [
            "",
            ".",
            ".example.com",
            "example..com",
            "example.com.",
            "-bad.example.com",
            "bad-.example.com",
            "exa mple.com",
            "under_score.example.com",
            "ex@mple.com",
            "example.com/path",
            "example.com:80",
            "[::1]",
            "fe80::1%eth0",
            "caf\u{e9}.example",
        ] {
            assert!(!is_valid(host), "{host:?}");
        }
    }

    #[test]
    fn control_characters_and_nul_are_rejected() {
        for host in
            ["exa\0mple.com", "example.com\0", "exam\nple.com", "exam\tple.com", "\u{7f}.example", "a\r\nb"]
        {
            assert!(!is_valid(host), "{host:?}");
        }
    }

    #[test]
    fn length_limits_are_enforced_on_the_name_and_on_each_label() {
        let label = "a".repeat(MAX_LABEL_BYTES);
        assert!(is_valid(&label));
        assert!(!is_valid(&"a".repeat(MAX_LABEL_BYTES + 1)));
        let longest = [label.as_str(); 3].join(".") + ".com";
        assert!(longest.len() <= MAX_HOST_BYTES);
        assert!(is_valid(&longest));
        let too_long = format!("{longest}.{}", "b".repeat(MAX_HOST_BYTES));
        assert!(!is_valid(&too_long));
        let exactly_max = format!(
            "{}.{}.{}.{}",
            "a".repeat(MAX_LABEL_BYTES),
            "b".repeat(MAX_LABEL_BYTES),
            "c".repeat(MAX_LABEL_BYTES),
            "d".repeat(MAX_LABEL_BYTES - 2)
        );
        assert_eq!(exactly_max.len(), MAX_HOST_BYTES);
        assert!(is_valid(&exactly_max));
        assert!(!is_valid(&format!("{exactly_max}e")));
    }

    #[test]
    fn names_whose_last_label_is_numeric_are_rejected() {
        for host in ["1.2.3", "127.1", "example.123", "2130706433", "1.2.3.4.5"] {
            assert!(!is_valid(host), "{host}");
        }
    }
}
