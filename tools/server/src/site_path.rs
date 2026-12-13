use std::path::{Path, PathBuf};

use percent_encoding::percent_decode_str;

const SEGMENT_SEPARATOR: char = '/';
const HIDDEN_PREFIX: char = '.';
const FORBIDDEN_SEGMENT_CHARS: [char; 2] = ['\\', '\0'];

#[must_use]
pub fn resolve(root: &Path, url_path: &str) -> Option<PathBuf> {
    let decoded = percent_decode_str(url_path).decode_utf8().ok()?;
    let mut path = root.to_path_buf();
    for segment in decoded.split(SEGMENT_SEPARATOR).filter(|segment| !segment.is_empty()) {
        if !is_servable(segment) {
            return None;
        }
        path.push(segment);
    }
    Some(path)
}

fn is_servable(segment: &str) -> bool {
    !segment.starts_with(HIDDEN_PREFIX) && !segment.contains(FORBIDDEN_SEGMENT_CHARS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolved(url_path: &str) -> Option<PathBuf> {
        resolve(Path::new("/srv/site"), url_path)
    }

    #[test]
    fn root_resolves_to_the_site_directory() {
        assert_eq!(resolved("/"), Some(PathBuf::from("/srv/site")));
    }

    #[test]
    fn nested_paths_are_joined_under_the_root() {
        assert_eq!(resolved("/assets/app.js"), Some(PathBuf::from("/srv/site/assets/app.js")));
        assert_eq!(resolved("//assets///app.js"), Some(PathBuf::from("/srv/site/assets/app.js")));
    }

    #[test]
    fn percent_escapes_are_decoded_before_checks() {
        assert_eq!(resolved("/a%20b.txt"), Some(PathBuf::from("/srv/site/a b.txt")));
    }

    #[test]
    fn traversal_is_refused_in_every_encoding() {
        for url_path in [
            "/..",
            "/../secret",
            "/a/../../secret",
            "/%2e%2e/secret",
            "/%2E%2E/secret",
            "/a/%2e%2e/%2e%2e/secret",
            "/..%2fsecret",
            "/..%5csecret",
            "/a%5c..%5csecret",
        ] {
            assert_eq!(resolved(url_path), None, "{url_path}");
        }
    }

    #[test]
    fn dotfiles_and_dot_directories_are_refused() {
        for url_path in ["/.env", "/.git/config", "/a/.hidden", "/%2eenv", "/."] {
            assert_eq!(resolved(url_path), None, "{url_path}");
        }
    }

    #[test]
    fn invalid_utf8_and_nul_are_refused() {
        assert_eq!(resolved("/%ff"), None);
        assert_eq!(resolved("/a%00b"), None);
    }
}
