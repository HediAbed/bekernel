use bekernel_server::Policy;

use crate::support::{
    HttpResponse, IMAGE_LEN, IMAGE_NAME, MANIFEST_BODY, MANIFEST_NAME, PAGE_HTML, SECRET_FILE_CONTENT,
    TestResult, TestServer, WASM_MAGIC, get, http, image_bytes,
};

const IMMUTABLE: &str = "public, max-age=31536000, immutable";

const SECURITY_HEADERS: [(&str, &str); 6] = [
    ("cross-origin-opener-policy", "same-origin"),
    ("cross-origin-embedder-policy", "require-corp"),
    ("cross-origin-resource-policy", "same-origin"),
    ("x-content-type-options", "nosniff"),
    ("referrer-policy", "no-referrer"),
    (
        "content-security-policy",
        "default-src 'self'; script-src 'self' 'wasm-unsafe-eval' blob:; worker-src 'self' blob:; \
         connect-src 'self'; img-src 'self' data: blob:; style-src 'self'; object-src 'none'; \
         base-uri 'none'; frame-ancestors 'none'; form-action 'none'",
    ),
];

fn assert_security_headers(response: &HttpResponse) {
    for (name, expected) in SECURITY_HEADERS {
        assert_eq!(response.header(name), Some(expected), "{name} on status {}", response.status);
    }
}

fn image_path() -> String {
    format!("/image/{IMAGE_NAME}")
}

async fn server() -> TestResult<TestServer> {
    TestServer::start(Policy::strict()).await
}

#[tokio::test]
async fn page_carries_security_headers_and_revalidation_policy() -> TestResult {
    let server = server().await?;
    let response = get(server.address, "/").await?;
    assert_eq!(response.status, 200);
    assert_eq!(response.body, PAGE_HTML.as_bytes());
    assert_eq!(response.header("content-type"), Some("text/html; charset=utf-8"));
    assert_eq!(response.header("cache-control"), Some("no-cache"));
    assert!(response.header("etag").is_some_and(|etag| etag.starts_with('"')));
    assert_security_headers(&response);
    Ok(())
}

#[tokio::test]
async fn not_found_carries_security_headers() -> TestResult {
    let server = server().await?;
    let response = get(server.address, "/no/such/file.js").await?;
    assert_eq!(response.status, 404);
    assert_eq!(response.body, b"not found\n");
    assert_security_headers(&response);
    Ok(())
}

#[tokio::test]
async fn image_carries_security_headers() -> TestResult {
    let server = server().await?;
    let response = get(server.address, &image_path()).await?;
    assert_eq!(response.status, 200);
    assert_security_headers(&response);
    Ok(())
}

#[tokio::test]
async fn rejections_carry_security_headers() -> TestResult {
    let server = server().await?;
    let foreign_host = http(server.address, "GET", "/", &[("Host", "example.com")]).await?;
    assert_eq!(foreign_host.status, 403);
    assert_security_headers(&foreign_host);
    let post = http(server.address, "POST", "/", &[]).await?;
    assert_eq!(post.status, 405);
    assert_security_headers(&post);
    Ok(())
}

#[tokio::test]
async fn page_assets_get_the_right_content_types() -> TestResult {
    let server = server().await?;
    let cases = [
        ("/app.js", "text/javascript; charset=utf-8"),
        ("/app.mjs", "text/javascript; charset=utf-8"),
        ("/style.css", "text/css; charset=utf-8"),
        ("/logo.svg", "image/svg+xml"),
        ("/kernel.wasm", "application/wasm"),
        ("/data.json", "application/json; charset=utf-8"),
        ("/index.html", "text/html; charset=utf-8"),
        ("/sub/", "text/html; charset=utf-8"),
    ];
    for (path, content_type) in cases {
        let response = get(server.address, path).await?;
        assert_eq!(response.status, 200, "{path}");
        assert_eq!(response.header("content-type"), Some(content_type), "{path}");
    }
    let wasm = get(server.address, "/kernel.wasm").await?;
    assert_eq!(wasm.body, WASM_MAGIC);
    Ok(())
}

#[tokio::test]
async fn non_loopback_host_is_forbidden() -> TestResult {
    let server = server().await?;
    for host in ["example.com", "example.com:7317", "192.168.1.5", "localhost.example.com", "evil@localhost"]
    {
        let response = http(server.address, "GET", "/", &[("Host", host)]).await?;
        assert_eq!(response.status, 403, "{host}");
        assert_eq!(response.body, b"forbidden host\n", "{host}");
    }
    let image = http(server.address, "GET", &image_path(), &[("Host", "example.com")]).await?;
    assert_eq!(image.status, 403);
    Ok(())
}

#[tokio::test]
async fn loopback_host_spellings_are_accepted() -> TestResult {
    let server = server().await?;
    for host in ["localhost", "localhost:7317", "127.0.0.1", "[::1]:7317", "LOCALHOST"] {
        let response = http(server.address, "GET", "/", &[("Host", host)]).await?;
        assert_eq!(response.status, 200, "{host}");
    }
    Ok(())
}

#[tokio::test]
async fn methods_other_than_get_and_head_are_refused() -> TestResult {
    let server = server().await?;
    for method in ["POST", "PUT", "DELETE", "PATCH", "OPTIONS"] {
        let response = http(server.address, method, "/", &[]).await?;
        assert_eq!(response.status, 405, "{method}");
        assert_eq!(response.header("allow"), Some("GET, HEAD"), "{method}");
        assert_eq!(response.body, b"method not allowed\n", "{method}");
    }
    let image = http(server.address, "POST", &image_path(), &[]).await?;
    assert_eq!(image.status, 405);
    Ok(())
}

#[tokio::test]
async fn path_traversal_is_refused_in_every_spelling() -> TestResult {
    let server = server().await?;
    let paths = [
        "/../outside.txt",
        "/sub/../../outside.txt",
        "/%2e%2e/outside.txt",
        "/%2E%2E/outside.txt",
        "/..%2foutside.txt",
        "/..%5coutside.txt",
        "/sub/%2e%2e/%2e%2e/outside.txt",
        "/image/../outside.txt",
    ];
    for path in paths {
        let response = get(server.address, path).await?;
        assert_eq!(response.status, 404, "{path}");
        assert_ne!(response.body, SECRET_FILE_CONTENT.as_bytes(), "{path}");
    }
    Ok(())
}

#[tokio::test]
async fn dotfiles_are_refused() -> TestResult {
    let server = server().await?;
    for path in ["/.secret", "/%2esecret", "/sub/.hidden", "/./index.html", "/.", "/sub/."] {
        let response = get(server.address, path).await?;
        assert_eq!(response.status, 404, "{path}");
        assert_ne!(response.body, SECRET_FILE_CONTENT.as_bytes(), "{path}");
    }
    Ok(())
}

#[tokio::test]
async fn image_is_served_whole_with_range_support_advertised() -> TestResult {
    let server = server().await?;
    let response = get(server.address, &image_path()).await?;
    assert_eq!(response.status, 200);
    assert_eq!(response.header("content-type"), Some("application/octet-stream"));
    assert_eq!(response.header("accept-ranges"), Some("bytes"));
    assert_eq!(response.header("content-length"), Some(IMAGE_LEN.to_string().as_str()));
    assert!(response.header("etag").is_some());
    assert_eq!(response.body, image_bytes());
    Ok(())
}

#[tokio::test]
async fn a_layer_is_cached_for_good_and_the_manifest_is_revalidated_every_time() -> TestResult {
    let server = server().await?;
    let layer = get(server.address, &image_path()).await?;
    assert_eq!(layer.header("cache-control"), Some(IMMUTABLE));
    let ranged = http(server.address, "GET", &image_path(), &[("Range", "bytes=0-9")]).await?;
    assert_eq!(ranged.header("cache-control"), Some(IMMUTABLE));
    let manifest = get(server.address, &format!("/image/{MANIFEST_NAME}")).await?;
    assert_eq!(manifest.status, 200);
    assert_eq!(manifest.body, MANIFEST_BODY.as_bytes());
    assert_eq!(manifest.header("content-type"), Some("application/json; charset=utf-8"));
    assert_eq!(manifest.header("cache-control"), Some("no-cache"));
    Ok(())
}

#[tokio::test]
async fn image_range_returns_partial_content_with_the_right_bytes() -> TestResult {
    let server = server().await?;
    let image = image_bytes();
    let cases: [(&str, usize, usize); 5] = [
        ("bytes=10-19", 10, 19),
        ("bytes=131000-132000", 131_000, 132_000),
        ("bytes=299990-", 299_990, IMAGE_LEN - 1),
        ("bytes=-100", IMAGE_LEN - 100, IMAGE_LEN - 1),
        ("bytes=299000-999999", 299_000, IMAGE_LEN - 1),
    ];
    for (range, first, last) in cases {
        let response = http(server.address, "GET", &image_path(), &[("Range", range)]).await?;
        assert_eq!(response.status, 206, "{range}");
        let expected_range = format!("bytes {first}-{last}/{IMAGE_LEN}");
        assert_eq!(response.header("content-range"), Some(expected_range.as_str()), "{range}");
        assert_eq!(
            response.header("content-length"),
            Some((last - first + 1).to_string().as_str()),
            "{range}"
        );
        assert_eq!(response.body, image[first..=last], "{range}");
        assert_security_headers(&response);
    }
    Ok(())
}

#[tokio::test]
async fn unsatisfiable_range_is_416_with_the_total_length() -> TestResult {
    let server = server().await?;
    let range = format!("bytes={IMAGE_LEN}-");
    let response = http(server.address, "GET", &image_path(), &[("Range", range.as_str())]).await?;
    assert_eq!(response.status, 416);
    let expected = format!("bytes */{IMAGE_LEN}");
    assert_eq!(response.header("content-range"), Some(expected.as_str()));
    assert_security_headers(&response);
    Ok(())
}

#[tokio::test]
async fn multi_range_requests_fall_back_to_the_full_image() -> TestResult {
    let server = server().await?;
    let response = http(server.address, "GET", &image_path(), &[("Range", "bytes=0-1,5-9")]).await?;
    assert_eq!(response.status, 200);
    assert_eq!(response.body, image_bytes());
    Ok(())
}

#[tokio::test]
async fn head_on_the_image_reports_length_without_a_body() -> TestResult {
    let server = server().await?;
    let response = http(server.address, "HEAD", &image_path(), &[]).await?;
    assert_eq!(response.status, 200);
    assert_eq!(response.header("content-length"), Some(IMAGE_LEN.to_string().as_str()));
    assert_eq!(response.header("accept-ranges"), Some("bytes"));
    assert_eq!(response.header("content-type"), Some("application/octet-stream"));
    assert!(response.header("etag").is_some());
    assert_eq!(response.body, b"");
    assert_security_headers(&response);
    Ok(())
}

#[tokio::test]
async fn head_on_a_page_reports_length_without_a_body() -> TestResult {
    let server = server().await?;
    let response = http(server.address, "HEAD", "/", &[]).await?;
    assert_eq!(response.status, 200);
    assert_eq!(response.header("content-length"), Some(PAGE_HTML.len().to_string().as_str()));
    assert_eq!(response.body, b"");
    Ok(())
}

#[tokio::test]
async fn matching_etag_yields_not_modified() -> TestResult {
    let server = server().await?;
    for path in ["/".to_owned(), image_path()] {
        let first = get(server.address, &path).await?;
        let etag = first.header("etag").ok_or("missing etag")?.to_owned();
        let revalidated = http(server.address, "GET", &path, &[("If-None-Match", etag.as_str())]).await?;
        assert_eq!(revalidated.status, 304, "{path}");
        assert!(revalidated.body.is_empty(), "{path}");
        assert_eq!(revalidated.header("etag"), Some(etag.as_str()), "{path}");
        let stale = http(server.address, "GET", &path, &[("If-None-Match", "\"stale\"")]).await?;
        assert_eq!(stale.status, 200, "{path}");
    }
    Ok(())
}

#[tokio::test]
async fn stale_if_range_returns_the_whole_image() -> TestResult {
    let server = server().await?;
    let response =
        http(server.address, "GET", &image_path(), &[("Range", "bytes=0-9"), ("If-Range", "\"stale\"")])
            .await?;
    assert_eq!(response.status, 200);
    assert_eq!(response.body.len(), IMAGE_LEN);
    Ok(())
}

#[tokio::test]
async fn only_files_directly_in_the_layers_directory_are_served_under_image() -> TestResult {
    let server = server().await?;
    let nested = format!("/image/{IMAGE_NAME}/extra");
    let below = format!("/image/sub/{IMAGE_NAME}");
    for path in [
        "/image/",
        "/image/other.erofs",
        nested.as_str(),
        below.as_str(),
        "/image/.secret",
        "/image/..%2fsite%2findex.html",
    ] {
        let response = get(server.address, path).await?;
        assert_eq!(response.status, 404, "{path}");
    }
    Ok(())
}

#[tokio::test]
async fn upgrade_requests_are_checked_before_routing() -> TestResult {
    let server = server().await?;
    let upgrade = [("Upgrade", "websocket"), ("Connection", "Upgrade")];
    let elsewhere = http(server.address, "GET", "/index.html", &upgrade).await?;
    assert_eq!(elsewhere.status, 404);
    assert_security_headers(&elsewhere);
    let no_origin = http(server.address, "GET", "/wisp/", &upgrade).await?;
    assert_eq!(no_origin.status, 403);
    assert_eq!(no_origin.body, b"forbidden origin\n");
    assert_security_headers(&no_origin);
    let foreign_host =
        http(server.address, "GET", "/wisp/", &[("Host", "example.com"), ("Upgrade", "websocket")]).await?;
    assert_eq!(foreign_host.status, 403);
    assert_eq!(foreign_host.body, b"forbidden host\n");
    Ok(())
}
