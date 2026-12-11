//! Client files sent compressed (gzip): three.js and the WASM are most of
//! the first download and shrink to about a quarter. Each file is
//! compressed once, when first asked for, and kept in memory until it
//! changes on disk. Files only: answers that hold somebody's data go out as
//! they are. Behind Caddy these pass through unchanged.

use std::collections::HashMap;
use std::io::Write;
use std::sync::{Arc, Mutex};

use axum::body::{Body, Bytes, to_bytes};
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::Response;
use flate2::Compression;
use flate2::write::GzEncoder;

use crate::locks::lock;

/// What compresses well; pictures already are.
const EXTENSIONS: [&str; 7] = ["css", "html", "js", "json", "svg", "wasm", "webmanifest"];
/// Larger than any client file.
const MAX_BYTES: usize = 32 * 1024 * 1024;

/// The compressed files by path.
#[derive(Default)]
pub struct Compressed(Mutex<HashMap<String, Entry>>);

struct Entry {
    /// What the file was like: its `Last-Modified` and `Content-Length`.
    stamp: Stamp,
    gzip: Bytes,
}

type Stamp = (Option<HeaderValue>, Option<HeaderValue>);

/// Middleware around the client files' service.
pub async fn gzip(
    State(compressed): State<Arc<Compressed>>,
    request: Request,
    next: Next,
) -> Response {
    let file = file_of(request.uri().path());
    let wanted = request.method() == Method::GET
        && !request.headers().contains_key(header::RANGE)
        && takes_gzip(request.headers());
    let mut response = next.run(request).await;
    let Some(file) = file else { return response };
    let headers = response.headers_mut();
    // Caches keep the two forms apart.
    headers.insert(header::VARY, HeaderValue::from_static("accept-encoding"));
    if !wanted || response.status() != StatusCode::OK {
        return response;
    }
    let headers = response.headers();
    let stamp: Stamp = (
        headers.get(header::LAST_MODIFIED).cloned(),
        headers.get(header::CONTENT_LENGTH).cloned(),
    );
    let kept = lock(&compressed.0)
        .get(&file)
        .filter(|e| e.stamp == stamp)
        .map(|e| e.gzip.clone());
    let (mut parts, body) = response.into_parts();
    let gzip = match kept {
        Some(gzip) => gzip,
        None => {
            let Some(gzip) = compress(body).await else {
                return server_error();
            };
            let entry = Entry {
                stamp,
                gzip: gzip.clone(),
            };
            lock(&compressed.0).insert(file, entry);
            gzip
        }
    };
    parts.headers.remove(header::ACCEPT_RANGES);
    parts
        .headers
        .insert(header::CONTENT_LENGTH, gzip.len().into());
    parts
        .headers
        .insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
    Response::from_parts(parts, Body::from(gzip))
}

/// Reads the whole file and compresses it, off the async threads.
async fn compress(body: Body) -> Option<Bytes> {
    let bytes = to_bytes(body, MAX_BYTES).await.ok()?;
    let gzip = tokio::task::spawn_blocking(move || {
        let mut out = GzEncoder::new(Vec::new(), Compression::default());
        out.write_all(&bytes).ok()?;
        out.finish().ok()
    });
    gzip.await.ok()?.map(Bytes::from)
}

fn server_error() -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::INTERNAL_SERVER_ERROR;
    response
}

/// The client file a path asks for, if it is one worth compressing. Only
/// plain spellings count (no `%6a`, `//` or `..`, which then go out as they
/// are): one name per file, so there is never more to keep than files.
fn file_of(path: &str) -> Option<String> {
    let path = path.strip_prefix('/')?;
    let path = if path.is_empty() { "index.html" } else { path };
    let plain = |part: &str| {
        !part.is_empty()
            && !part.starts_with('.')
            && (part.bytes()).all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    };
    let (_, extension) = path.rsplit_once('.')?;
    (path.split('/').all(plain) && EXTENSIONS.contains(&extension)).then(|| path.to_string())
}

/// Does `Accept-Encoding` list gzip (and not as `gzip;q=0`)?
fn takes_gzip(headers: &HeaderMap) -> bool {
    headers
        .get_all(header::ACCEPT_ENCODING)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .any(|coding| {
            let mut parts = coding.split(';').map(str::trim);
            let gzip = parts.next().is_some_and(|c| c.eq_ignore_ascii_case("gzip"));
            let refused = |p: &str| {
                let q = p.strip_prefix("q=").and_then(|q| q.parse::<f32>().ok());
                q == Some(0.0)
            };
            gzip && !parts.any(refused)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_paths_of_text_like_files_count() {
        assert_eq!(file_of("/").as_deref(), Some("index.html"));
        for file in ["js/main.js", "pkg/gallop_shared_bg.wasm", "icons/logo.svg"] {
            assert_eq!(file_of(&format!("/{file}")).as_deref(), Some(file));
        }
        for other in [
            "/icons/icon-192.png",
            "/js//main.js",
            "/js/../js/main.js",
            "/./js/main.js",
            "/js/%6dain.js",
            "/js/",
            "/nothing",
        ] {
            assert_eq!(file_of(other), None, "{other}");
        }
    }

    #[test]
    fn gzip_only_for_who_takes_it() {
        let takes = |value: &str| {
            let mut h = HeaderMap::new();
            h.insert(header::ACCEPT_ENCODING, value.parse().unwrap());
            takes_gzip(&h)
        };
        assert!(takes("gzip, deflate, br, zstd"));
        assert!(takes("br;q=1.0, GZIP;q=0.5"));
        assert!(!takes("br"));
        assert!(!takes("gzip;q=0, br"));
        assert!(!takes_gzip(&HeaderMap::new()));
    }
}
