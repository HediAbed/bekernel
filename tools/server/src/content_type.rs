use std::{ffi::OsStr, path::Path};

pub const OCTET_STREAM: &str = "application/octet-stream";
const HTML: &str = "text/html; charset=utf-8";
const JAVASCRIPT: &str = "text/javascript; charset=utf-8";
const CSS: &str = "text/css; charset=utf-8";
const JSON: &str = "application/json; charset=utf-8";
const PLAIN_TEXT: &str = "text/plain; charset=utf-8";
const JPEG: &str = "image/jpeg";

const BY_EXTENSION: [(&str, &str); 15] = [
    ("html", HTML),
    ("htm", HTML),
    ("js", JAVASCRIPT),
    ("mjs", JAVASCRIPT),
    ("css", CSS),
    ("svg", "image/svg+xml"),
    ("wasm", "application/wasm"),
    ("json", JSON),
    ("map", JSON),
    ("txt", PLAIN_TEXT),
    ("png", "image/png"),
    ("jpg", JPEG),
    ("jpeg", JPEG),
    ("ico", "image/x-icon"),
    ("woff2", "font/woff2"),
];

#[must_use]
pub fn for_path(path: &Path) -> &'static str {
    path.extension()
        .and_then(OsStr::to_str)
        .and_then(|extension| BY_EXTENSION.iter().find(|(known, _)| known.eq_ignore_ascii_case(extension)))
        .map_or(OCTET_STREAM, |&(_, content_type)| content_type)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_assets_get_their_documented_types() {
        let cases = [
            ("index.html", "text/html; charset=utf-8"),
            ("app.js", "text/javascript; charset=utf-8"),
            ("worker.mjs", "text/javascript; charset=utf-8"),
            ("style.css", "text/css; charset=utf-8"),
            ("logo.svg", "image/svg+xml"),
            ("kernel.wasm", "application/wasm"),
            ("manifest.json", "application/json; charset=utf-8"),
        ];
        for (name, expected) in cases {
            assert_eq!(for_path(Path::new(name)), expected, "{name}");
        }
    }

    #[test]
    fn extension_match_ignores_case_and_directories() {
        assert_eq!(for_path(Path::new("assets/KERNEL.WASM")), "application/wasm");
        assert_eq!(for_path(Path::new("v1.2/readme")), OCTET_STREAM);
    }

    #[test]
    fn unknown_or_missing_extension_is_binary() {
        assert_eq!(for_path(Path::new("disk.img")), OCTET_STREAM);
        assert_eq!(for_path(Path::new("noextension")), OCTET_STREAM);
    }
}
