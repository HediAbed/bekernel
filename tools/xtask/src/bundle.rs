const BANNER_START: &[u8] = b"Linux version 7";
const BANNER_LIMIT: usize = 512;
const BUILD_ID_MARK: &[u8] = b" #";
pub const BUILD_ID_LENGTH: usize = 12;

fn is_lower_hex(byte: u8) -> bool {
    matches!(byte, b'0'..=b'9' | b'a'..=b'f')
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|window| window == needle)
}

pub fn kernel_build_id(bundle: &[u8]) -> Option<String> {
    let banner = &bundle[find(bundle, BANNER_START)?..];
    let banner = &banner[..banner.len().min(BANNER_LIMIT)];
    let id_start = find(banner, BUILD_ID_MARK)? + BUILD_ID_MARK.len();
    let id = banner.get(id_start..id_start + BUILD_ID_LENGTH)?;
    id.iter().copied().all(is_lower_hex).then(|| String::from_utf8_lossy(id).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const BANNER: &[u8] = b"\0Linux version 7.3.4+ (bekernel@bekernel) (clang version 22.1.8, LLD 22.1.8) #603f80190af8 Mon Nov 30 11:42:45 UTC 2026\n";

    #[test]
    fn reads_the_build_id_from_the_kernel_banner() {
        assert_eq!(kernel_build_id(BANNER).as_deref(), Some("603f80190af8"));
    }

    #[test]
    fn ignores_a_format_string_before_the_banner() {
        let bundle = [b"Linux version %s (%s) %s\0".as_slice(), BANNER].concat();
        assert_eq!(kernel_build_id(&bundle).as_deref(), Some("603f80190af8"));
    }

    #[test]
    fn finds_no_id_when_the_banner_has_none() {
        assert_eq!(kernel_build_id(b"Linux version 7.3.4+ (a@b) Mon Nov 30\n"), None);
        assert_eq!(kernel_build_id(b"nothing here"), None);
        assert_eq!(kernel_build_id(b"Linux version 7.3 #XYZ12345678 x"), None);
    }
}
