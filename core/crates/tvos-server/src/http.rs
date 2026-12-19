use std::collections::HashMap;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Json;
use axum::body::Body;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Extension, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, Method, Request, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use serde::{Deserialize, Serialize};
use tokio::sync::{Semaphore, broadcast};
use tower_http::cors::CorsLayer;
use tower_http::services::ServeDir;
use tvos_protocol::build_placeholder_svg;

use crate::backend::{BoxFuture, CoreBackend, HealthSnapshot};

pub const MAX_IMAGE_PROXY_BYTES: usize = 2 * 1024 * 1024;
pub const IMAGE_PROXY_NEGATIVE_TTL_SECS: u64 = 30;
pub const IMAGE_PROXY_WEBP_CONCURRENCY: usize = 2;
const MAX_NEGATIVE_CACHE_ENTRIES: usize = 512;
const MAX_IMAGE_REDIRECTS: usize = 3;
const MAX_STATIC_ETAG_BYTES: usize = 16 * 1024 * 1024;
const MAX_IMAGE_URL_LEN: usize = 2048;

#[derive(Clone)]
pub struct HttpState {
    pub backend: Arc<dyn CoreBackend>,
    pub remote_dist: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageFetchOutcome {
    Bytes(Vec<u8>),
    Redirect { location: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageFetchError {
    TooLarge,
    Upstream(String),
}

pub trait ImageFetcher: Send + Sync {
    fn fetch(&self, url: &str) -> BoxFuture<'_, Result<ImageFetchOutcome, ImageFetchError>>;
}

fn find_header_end(buf: &[u8]) -> Option<(usize, usize)> {
    let mut i = 0;
    while i < buf.len() {
        if buf[i..].starts_with(b"\r\n\r\n") {
            return Some((i, i + 4));
        }
        if buf[i..].starts_with(b"\n\n") {
            return Some((i, i + 2));
        }
        i += 1;
    }
    None
}

pub fn parse_curl_http_response(raw: &[u8]) -> Result<ImageFetchOutcome, ImageFetchError> {
    let mut rest = raw;
    loop {
        let Some((hdr_end, body_start)) = find_header_end(rest) else {
            return Err(ImageFetchError::Upstream("malformed HTTP response".to_owned()));
        };
        let header_text = std::str::from_utf8(&rest[..hdr_end])
            .map_err(|_| ImageFetchError::Upstream("non-UTF8 HTTP headers".to_owned()))?;
        let mut lines = header_text.lines();
        let status_line = lines
            .next()
            .ok_or_else(|| ImageFetchError::Upstream("missing HTTP status line".to_owned()))?
            .trim();
        let mut parts = status_line.split_whitespace();
        let proto = parts.next().unwrap_or_default();
        if !proto.starts_with("HTTP/") {
            return Err(ImageFetchError::Upstream("invalid HTTP status line".to_owned()));
        }
        let status: u16 = parts
            .next()
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| ImageFetchError::Upstream("invalid HTTP status code".to_owned()))?;
        let reason = parts.collect::<Vec<_>>().join(" ");

        if (100..200).contains(&status)
            || (status == 200 && reason.eq_ignore_ascii_case("connection established"))
        {
            rest = &rest[body_start..];
            continue;
        }

        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            let location = lines
                .filter_map(|line| line.split_once(':'))
                .find(|(k, _)| k.trim().eq_ignore_ascii_case("location"))
                .map(|(_, v)| v.trim().to_owned())
                .filter(|v| !v.is_empty())
                .ok_or_else(|| {
                    ImageFetchError::Upstream(format!("HTTP {status} missing Location header"))
                })?;
            return Ok(ImageFetchOutcome::Redirect { location });
        }

        if !(200..300).contains(&status) {
            return Err(ImageFetchError::Upstream(format!(
                "upstream returned HTTP {status}"
            )));
        }

        let body = &rest[body_start..];
        if body.len() > MAX_IMAGE_PROXY_BYTES {
            return Err(ImageFetchError::TooLarge);
        }
        return Ok(ImageFetchOutcome::Bytes(body.to_vec()));
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct CurlImageFetcher;

impl ImageFetcher for CurlImageFetcher {
    fn fetch(&self, url: &str) -> BoxFuture<'_, Result<ImageFetchOutcome, ImageFetchError>> {
        let target = url.to_owned();
        Box::pin(async move {
            let output = tokio::task::spawn_blocking(move || {
                std::process::Command::new("curl")
                    .args([
                        "-fsS",
                        "-i",
                        "--proto",
                        "=https",
                        "--max-time",
                        "8",
                        "--max-filesize",
                        "2097152",
                        "--",
                        &target,
                    ])
                    .output()
            })
            .await
            .map_err(|err| ImageFetchError::Upstream(format!("join error: {err}")))?
            .map_err(|err| ImageFetchError::Upstream(format!("curl spawn error: {err}")))?;

            if !output.status.success() {
                if output.status.code() == Some(63) {
                    return Err(ImageFetchError::TooLarge);
                }
                return Err(ImageFetchError::Upstream(format!(
                    "curl failed with status {:?}",
                    output.status.code()
                )));
            }
            parse_curl_http_response(&output.stdout)
        })
    }
}

type InflightImageResult = Result<Vec<u8>, (StatusCode, &'static str)>;
type InflightImageMap = HashMap<String, broadcast::Sender<InflightImageResult>>;
type NegativeImageMap = HashMap<String, (Instant, StatusCode, &'static str)>;

#[derive(Clone)]
pub struct ImageProxyRuntime {
    allowlist: Vec<String>,
    fetcher: Arc<dyn ImageFetcher>,
    inflight: Arc<Mutex<InflightImageMap>>,
    negative_cache: Arc<Mutex<NegativeImageMap>>,
    webp_semaphore: Arc<Semaphore>,
}

impl ImageProxyRuntime {
    pub fn new(allowlist: Vec<String>, fetcher: Arc<dyn ImageFetcher>) -> Self {
        Self {
            allowlist,
            fetcher,
            inflight: Arc::new(Mutex::new(HashMap::new())),
            negative_cache: Arc::new(Mutex::new(HashMap::new())),
            webp_semaphore: Arc::new(Semaphore::new(IMAGE_PROXY_WEBP_CONCURRENCY)),
        }
    }
}

impl Default for ImageProxyRuntime {
    fn default() -> Self {
        Self::new(Vec::new(), Arc::new(CurlImageFetcher))
    }
}

struct InflightImageGuard {
    map: Arc<Mutex<InflightImageMap>>,
    key: String,
}

impl Drop for InflightImageGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.map.lock() {
            guard.remove(&self.key);
        }
    }
}

/// Strip Cloudflare `/cdn-cgi/image/<params>/` resize proxy prefixes from an HTTPS URL.
pub fn strip_cdn_cgi_image_prefix(url: &str) -> String {
    let mut current = url.trim().to_owned();
    for _ in 0..4 {
        let Some(scheme_len) = current
            .get(..8)
            .filter(|s| s.eq_ignore_ascii_case("https://"))
            .map(|_| 8)
            .or_else(|| {
                current
                    .get(..7)
                    .filter(|s| s.eq_ignore_ascii_case("http://"))
                    .map(|_| 7)
            })
        else {
            break;
        };
        let after_scheme = &current[scheme_len..];
        let Some(marker_pos) = after_scheme.find("/cdn-cgi/image/") else {
            break;
        };
        let origin = &current[..scheme_len + marker_pos];
        let after_marker = &after_scheme[marker_pos + "/cdn-cgi/image/".len()..];
        let Some(params_end) = after_marker.find('/') else {
            break;
        };
        let rest = &after_marker[params_end + 1..];
        if rest.is_empty() {
            break;
        }
        if rest.starts_with("https://") || rest.starts_with("http://") {
            current = rest.to_owned();
        } else {
            current = format!("{origin}/{}", rest.trim_start_matches('/'));
        }
    }
    current
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct HealthResponse {
    status: &'static str,
    rss_bytes: u64,
    #[serde(flatten)]
    snapshot: HealthSnapshot,
}

#[derive(Debug, Deserialize)]
pub struct CacheImgQuery {
    url: String,
}

pub fn compute_etag(bytes: &[u8]) -> String {
    const FNV1A_128_OFFSET: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    const FNV1A_128_PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;

    let mut hash = FNV1A_128_OFFSET;
    for &b in bytes {
        hash ^= u128::from(b);
        hash = hash.wrapping_mul(FNV1A_128_PRIME);
    }
    format!("\"{hash:032x}\"")
}

fn normalize_etag_token(token: &str) -> &str {
    let trimmed = token.trim();
    trimmed
        .strip_prefix("W/")
        .or_else(|| trimmed.strip_prefix("w/"))
        .unwrap_or(trimmed)
        .trim()
}

pub fn etag_matches(if_none_match: &str, etag: &str) -> bool {
    let trimmed = if_none_match.trim();
    if trimmed.is_empty() {
        return false;
    }
    if trimmed == "*" {
        return true;
    }
    let expected = normalize_etag_token(etag);
    trimmed
        .split(',')
        .any(|candidate| normalize_etag_token(candidate) == expected)
}

fn request_etag_matches(headers: &HeaderMap, etag: &str) -> bool {
    headers
        .get(header::IF_NONE_MATCH)
        .and_then(|val| val.to_str().ok())
        .is_some_and(|inm| etag_matches(inm, etag))
}

fn not_modified_response(etag: &str, cache_control: HeaderValue) -> Response {
    let mut resp = Response::new(Body::empty());
    *resp.status_mut() = StatusCode::NOT_MODIFIED;
    let headers = resp.headers_mut();
    if let Ok(val) = HeaderValue::from_str(etag) {
        headers.insert(header::ETAG, val);
    }
    headers.insert(header::CACHE_CONTROL, cache_control);
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    resp
}

fn cached_bytes_response(
    req_headers: &HeaderMap,
    bytes: Vec<u8>,
    content_type: &'static str,
    cache_control: &'static str,
) -> Response {
    let etag = compute_etag(&bytes);
    let cc = HeaderValue::from_static(cache_control);
    if request_etag_matches(req_headers, &etag) {
        return not_modified_response(&etag, cc);
    }

    let mut resp = Response::new(Body::from(bytes));
    *resp.status_mut() = StatusCode::OK;
    let headers = resp.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    headers.insert(header::CACHE_CONTROL, cc);
    if let Ok(val) = HeaderValue::from_str(&etag) {
        headers.insert(header::ETAG, val);
    }
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    resp
}

fn error_response(status: StatusCode, msg: &'static str) -> Response {
    (
        status,
        [(
            header::ACCESS_CONTROL_ALLOW_ORIGIN,
            HeaderValue::from_static("*"),
        )],
        msg,
    )
        .into_response()
}

pub fn detect_image_content_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else {
        None
    }
}

fn is_valid_hostname_label(label: &str) -> bool {
    !label.is_empty()
        && !label.starts_with('-')
        && !label.ends_with('-')
        && label
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn is_forbidden_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, c, _d] = v4.octets();
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || a == 0
                || v4.is_broadcast()
                || v4.is_multicast()
                || (a == 100 && (b & 0xC0) == 64)
                || (a == 192 && b == 0 && c == 0)
                || (a == 192 && b == 0 && c == 2)
                || (a == 198 && (b == 18 || b == 19))
                || (a == 198 && b == 51 && c == 100)
                || (a == 203 && b == 0 && c == 113)
                || a >= 240
        }
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_forbidden_ip(IpAddr::V4(mapped));
            }
            let segs = v6.segments();
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (segs[0] & 0xfe00) == 0xfc00
                || (segs[0] & 0xffc0) == 0xfe80
        }
    }
}

fn is_host_allowlisted(host_lower: &str, allowlist: &[String]) -> bool {
    for raw_pattern in allowlist {
        let pat = raw_pattern
            .trim()
            .trim_end_matches('.')
            .to_ascii_lowercase();
        if pat.is_empty() {
            continue;
        }
        if let Some(suffix) = pat.strip_prefix("*.") {
            if !suffix.is_empty()
                && host_lower.len() > suffix.len() + 1
                && host_lower.ends_with(suffix)
                && host_lower.as_bytes()[host_lower.len() - suffix.len() - 1] == b'.'
            {
                return true;
            }
        } else if host_lower == pat {
            return true;
        }
    }
    false
}

pub fn validate_proxy_image_url(
    raw_url: &str,
    allowlist: &[String],
) -> Result<(String, String), (StatusCode, &'static str)> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_IMAGE_URL_LEN {
        return Err((StatusCode::BAD_REQUEST, "Invalid image url"));
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() || c.is_whitespace())
    {
        return Err((StatusCode::BAD_REQUEST, "Invalid image url characters"));
    }
    let Some(scheme_prefix) = trimmed.get(..8) else {
        return Err((StatusCode::BAD_REQUEST, "Only https:// URLs are allowed"));
    };
    if !scheme_prefix.eq_ignore_ascii_case("https://") {
        return Err((StatusCode::BAD_REQUEST, "Only https:// URLs are allowed"));
    }

    let after_scheme = &trimmed[8..];
    let auth_end = after_scheme
        .find(['/', '?', '#'])
        .unwrap_or(after_scheme.len());
    let authority = &after_scheme[..auth_end];
    let suffix = &after_scheme[auth_end..];

    if authority.is_empty()
        || authority.contains('@')
        || authority.contains('\\')
        || suffix.starts_with('\\')
    {
        return Err((StatusCode::BAD_REQUEST, "Invalid URL authority"));
    }

    let (host_raw, is_ipv6) = if let Some(rest) = authority.strip_prefix('[') {
        let Some(end_bracket) = rest.find(']') else {
            return Err((StatusCode::BAD_REQUEST, "Invalid IPv6 host"));
        };
        let ip_literal = &rest[..end_bracket];
        let port_part = &rest[end_bracket + 1..];
        if !port_part.is_empty() {
            let Some(port_str) = port_part.strip_prefix(':') else {
                return Err((StatusCode::BAD_REQUEST, "Invalid host port"));
            };
            let port: u16 = port_str
                .parse()
                .map_err(|_| (StatusCode::BAD_REQUEST, "Invalid port"))?;
            if port != 443 {
                return Err((StatusCode::FORBIDDEN, "Non-443 port forbidden"));
            }
        }
        (ip_literal, true)
    } else if let Some((h, port_str)) = authority.split_once(':') {
        if h.contains(':') || port_str.contains(':') || port_str.is_empty() {
            return Err((StatusCode::BAD_REQUEST, "Invalid host port"));
        }
        let port: u16 = port_str
            .parse()
            .map_err(|_| (StatusCode::BAD_REQUEST, "Invalid port"))?;
        if port != 443 {
            return Err((StatusCode::FORBIDDEN, "Non-443 port forbidden"));
        }
        (h, false)
    } else {
        (authority, false)
    };

    let host_lower = host_raw.trim_end_matches('.').to_ascii_lowercase();
    if host_lower.is_empty() || host_lower.starts_with('.') || host_lower.contains("..") {
        return Err((StatusCode::BAD_REQUEST, "Invalid hostname"));
    }

    if is_ipv6 {
        let ip: IpAddr = host_lower
            .parse()
            .map_err(|_| (StatusCode::BAD_REQUEST, "Invalid IPv6 address"))?;
        if is_forbidden_ip(ip) {
            return Err((StatusCode::FORBIDDEN, "SSRF address forbidden"));
        }
        if !is_host_allowlisted(&host_lower, allowlist) {
            return Err((StatusCode::FORBIDDEN, "Image host not allowlisted"));
        }
        return Ok((format!("https://[{host_lower}]{suffix}"), host_lower));
    }

    if host_lower == "localhost"
        || host_lower.ends_with(".localhost")
        || host_lower.ends_with(".local")
        || host_lower.ends_with(".internal")
    {
        return Err((StatusCode::FORBIDDEN, "Localhost forbidden"));
    }

    if let Ok(ip) = host_lower.parse::<IpAddr>() {
        if is_forbidden_ip(ip) {
            return Err((StatusCode::FORBIDDEN, "SSRF address forbidden"));
        }
        if !is_host_allowlisted(&host_lower, allowlist) {
            return Err((StatusCode::FORBIDDEN, "Image host not allowlisted"));
        }
        return Ok((format!("https://{host_lower}{suffix}"), host_lower));
    }

    if !host_lower.contains('.')
        || !host_lower.split('.').all(is_valid_hostname_label)
        || host_lower
            .split('.')
            .all(|lbl| lbl.bytes().all(|b| b.is_ascii_digit()) || lbl.starts_with("0x"))
    {
        return Err((StatusCode::BAD_REQUEST, "Invalid public hostname"));
    }

    if !is_host_allowlisted(&host_lower, allowlist) {
        return Err((StatusCode::FORBIDDEN, "Image host not allowlisted"));
    }

    Ok((format!("https://{host_lower}{suffix}"), host_lower))
}

pub fn image_cache_key_for_url(canonical_url: &str) -> String {
    const FNV1A_128_OFFSET: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    const FNV1A_128_PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;

    let mut hash = FNV1A_128_OFFSET;
    for &b in canonical_url.as_bytes() {
        hash ^= u128::from(b);
        hash = hash.wrapping_mul(FNV1A_128_PRIME);
    }
    format!("cache://img/{hash:032x}")
}

pub fn read_process_rss_bytes() -> u64 {
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix("VmRSS:") {
                let kb = rest
                    .split_whitespace()
                    .next()
                    .and_then(|num| num.parse::<u64>().ok());
                if let Some(val) = kb {
                    return val.saturating_mul(1024);
                }
            }
        }
    }
    if let Ok(statm) = std::fs::read_to_string("/proc/self/statm")
        && let Some(pages) = statm
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse::<u64>().ok())
    {
        return pages.saturating_mul(4096);
    }
    0
}

pub async fn health_handler(State(state): State<HttpState>) -> impl IntoResponse {
    let snapshot = state.backend.health_info();
    let payload = HealthResponse {
        status: "ok",
        rss_bytes: read_process_rss_bytes(),
        snapshot,
    };
    (
        StatusCode::OK,
        [(
            header::ACCESS_CONTROL_ALLOW_ORIGIN,
            HeaderValue::from_static("*"),
        )],
        Json(payload),
    )
}

fn resolve_redirect_url(base_url: &str, location: &str) -> Result<String, &'static str> {
    let loc = location.trim();
    if loc.is_empty() || loc.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("Invalid redirect Location");
    }
    if let Some(scheme_prefix) = loc.get(..8)
        && scheme_prefix.eq_ignore_ascii_case("https://")
    {
        return Ok(loc.to_owned());
    }
    let before_delim = loc.split(['/', '?', '#']).next().unwrap_or(loc);
    if loc.contains("://") || before_delim.contains(':') {
        return Err("Non-HTTPS redirect forbidden");
    }
    if loc.starts_with("//") {
        return Ok(format!("https:{loc}"));
    }

    let after_scheme = &base_url[8..];
    let auth_end = after_scheme
        .find(['/', '?', '#'])
        .map(|idx| 8 + idx)
        .unwrap_or(base_url.len());
    let origin = &base_url[..auth_end];

    if loc.starts_with('/') {
        return Ok(format!("{origin}{loc}"));
    }
    if loc.starts_with('?') {
        let path_end = base_url.find(['?', '#']).unwrap_or(base_url.len());
        return Ok(format!("{}{loc}", &base_url[..path_end]));
    }
    if loc.starts_with('#') {
        let frag_start = base_url.find('#').unwrap_or(base_url.len());
        return Ok(format!("{}{loc}", &base_url[..frag_start]));
    }

    let path_end = base_url.find(['?', '#']).unwrap_or(base_url.len());
    let base_without_query = &base_url[..path_end];
    let dir_end = base_without_query[auth_end..]
        .rfind('/')
        .map(|idx| auth_end + idx + 1)
        .unwrap_or(auth_end);
    if dir_end == auth_end {
        Ok(format!("{origin}/{loc}"))
    } else {
        Ok(format!("{}{loc}", &base_without_query[..dir_end]))
    }
}

pub async fn cache_img_handler(
    State(state): State<HttpState>,
    proxy_ext: Option<Extension<Arc<ImageProxyRuntime>>>,
    req_headers: HeaderMap,
    query: Result<Query<CacheImgQuery>, QueryRejection>,
) -> Response {
    let Ok(Query(params)) = query else {
        return error_response(StatusCode::BAD_REQUEST, "Missing or invalid url query");
    };
    let proxy = proxy_ext
        .map(|Extension(cfg)| cfg)
        .unwrap_or_else(|| Arc::new(ImageProxyRuntime::default()));

    let mut combined_allowlist = proxy.allowlist.clone();
    combined_allowlist.extend(state.backend.image_proxy_allowlist());

    let (validated_url, _) = match validate_proxy_image_url(&params.url, &combined_allowlist) {
        Ok(ok) => ok,
        Err((status, msg)) => return error_response(status, msg),
    };

    let stripped_url = strip_cdn_cgi_image_prefix(&validated_url);
    let canonical_url = if stripped_url != validated_url {
        match validate_proxy_image_url(&stripped_url, &combined_allowlist) {
            Ok((norm, _)) => norm,
            Err((status, msg)) => return error_response(status, msg),
        }
    } else {
        validated_url
    };

    let cache_key = image_cache_key_for_url(&canonical_url);
    if let Some(cached) = state.backend.get_cache_webp(&cache_key)
        && !cached.is_empty()
        && cached.len() <= MAX_IMAGE_PROXY_BYTES
    {
        let content_type =
            detect_image_content_type(&cached).unwrap_or("application/octet-stream");
        return cached_bytes_response(
            &req_headers,
            cached,
            content_type,
            "public, max-age=3600",
        );
    }

    // Check short-TTL negative cache for recently failed upstream URLs
    if let Ok(mut neg) = proxy.negative_cache.lock()
        && let Some(&(failed_at, status, msg)) = neg.get(&cache_key)
    {
        if failed_at.elapsed() < Duration::from_secs(IMAGE_PROXY_NEGATIVE_TTL_SECS) {
            return error_response(status, msg);
        }
        neg.remove(&cache_key);
    }

    // Singleflight coalescing: join an active fetch for the same normalized cache_key
    let (is_leader, leader_tx, mut follower_rx) = {
        let mut inflight = proxy.inflight.lock().expect("inflight image lock");
        if let Some(existing_tx) = inflight.get(&cache_key) {
            (false, None, Some(existing_tx.subscribe()))
        } else {
            let (tx, _) = broadcast::channel(1);
            inflight.insert(cache_key.clone(), tx.clone());
            (true, Some(tx), None)
        }
    };

    if !is_leader
        && let Some(ref mut rx) = follower_rx
    {
        match rx.recv().await {
            Ok(Ok(bytes)) => {
                let content_type =
                    detect_image_content_type(&bytes).unwrap_or("application/octet-stream");
                return cached_bytes_response(
                    &req_headers,
                    bytes,
                    content_type,
                    "public, max-age=3600",
                );
            }
            Ok(Err((status, msg))) => return error_response(status, msg),
            Err(_) => {
                if let Some(cached) = state.backend.get_cache_webp(&cache_key)
                    && !cached.is_empty()
                    && cached.len() <= MAX_IMAGE_PROXY_BYTES
                {
                    let content_type = detect_image_content_type(&cached)
                        .unwrap_or("application/octet-stream");
                    return cached_bytes_response(
                        &req_headers,
                        cached,
                        content_type,
                        "public, max-age=3600",
                    );
                }
                return error_response(StatusCode::BAD_GATEWAY, "Failed to fetch upstream image");
            }
        }
    }

    let _inflight_guard = InflightImageGuard {
        map: Arc::clone(&proxy.inflight),
        key: cache_key.clone(),
    };

    let fetch_result: InflightImageResult = async {
        let mut current_url = canonical_url.clone();
        let mut fetched_bytes: Option<Vec<u8>> = None;

        for hop in 0..=MAX_IMAGE_REDIRECTS {
            match proxy.fetcher.fetch(&current_url).await {
                Ok(ImageFetchOutcome::Bytes(bytes)) => {
                    fetched_bytes = Some(bytes);
                    break;
                }
                Ok(ImageFetchOutcome::Redirect { location }) => {
                    if hop == MAX_IMAGE_REDIRECTS {
                        return Err((StatusCode::BAD_GATEWAY, "Too many upstream redirects"));
                    }
                    let next_raw = resolve_redirect_url(&current_url, &location)
                        .map_err(|msg| (StatusCode::FORBIDDEN, msg))?;
                    let (next_canonical, _) =
                        validate_proxy_image_url(&next_raw, &combined_allowlist)
                            .map_err(|(_, msg)| (StatusCode::FORBIDDEN, msg))?;
                    current_url = next_canonical;
                }
                Err(ImageFetchError::TooLarge) => {
                    return Err((StatusCode::PAYLOAD_TOO_LARGE, "Upstream image exceeds 2 MB"));
                }
                Err(ImageFetchError::Upstream(_)) => {
                    return Err((StatusCode::BAD_GATEWAY, "Failed to fetch upstream image"));
                }
            }
        }

        let Some(fetched) = fetched_bytes else {
            return Err((StatusCode::BAD_GATEWAY, "Too many upstream redirects"));
        };

        if fetched.is_empty() {
            return Err((StatusCode::BAD_GATEWAY, "Empty upstream image"));
        }
        if fetched.len() > MAX_IMAGE_PROXY_BYTES {
            return Err((StatusCode::PAYLOAD_TOO_LARGE, "Upstream image exceeds 2 MB"));
        }

        Ok(fetched)
    }
    .await;

    match fetch_result {
        Ok(fetched) => {
            // Run CPU-bound WebP transcode / cache insert off Tokio async workers under Semaphore(2)
            let permit = proxy.webp_semaphore.clone().acquire_owned().await.ok();
            let backend_clone = Arc::clone(&state.backend);
            let key_clone = cache_key.clone();
            let bytes_clone = fetched.clone();
            let _ = tokio::task::spawn_blocking(move || {
                let _permit = permit;
                backend_clone.put_cache_webp(&key_clone, bytes_clone);
            })
            .await;

            if let Some(tx) = leader_tx {
                let _ = tx.send(Ok(fetched.clone()));
            }
            let content_type =
                detect_image_content_type(&fetched).unwrap_or("application/octet-stream");
            cached_bytes_response(
                &req_headers,
                fetched,
                content_type,
                "public, max-age=3600",
            )
        }
        Err((status, msg)) => {
            if (status == StatusCode::BAD_GATEWAY || status == StatusCode::PAYLOAD_TOO_LARGE)
                && let Ok(mut neg) = proxy.negative_cache.lock()
            {
                if neg.len() >= MAX_NEGATIVE_CACHE_ENTRIES {
                    let ttl = Duration::from_secs(IMAGE_PROXY_NEGATIVE_TTL_SECS);
                    neg.retain(|_, (ts, _, _)| ts.elapsed() < ttl);
                    if neg.len() >= MAX_NEGATIVE_CACHE_ENTRIES {
                        neg.clear();
                    }
                }
                neg.insert(cache_key.clone(), (Instant::now(), status, msg));
            }
            if let Some(tx) = leader_tx {
                let _ = tx.send(Err((status, msg)));
            }
            error_response(status, msg)
        }
    }
}

pub async fn cache_handler(
    State(state): State<HttpState>,
    req_headers: HeaderMap,
    Path(raw_path): Path<String>,
) -> Response {
    let clean = raw_path.trim_start_matches('/');
    if clean.is_empty() || clean.split('/').any(|seg| seg == "..") {
        return error_response(StatusCode::BAD_REQUEST, "Invalid cache path");
    }

    let cache_uri = format!("cache://{clean}");
    if let Some(cached) = state.backend.get_cache_webp(&cache_uri) {
        let content_type = detect_image_content_type(&cached).unwrap_or("image/webp");
        return cached_bytes_response(
            &req_headers,
            cached,
            content_type,
            "public, max-age=3600",
        );
    }

    let svg = build_placeholder_svg(clean).into_bytes();
    cached_bytes_response(
        &req_headers,
        svg,
        "image/svg+xml; charset=utf-8",
        "public, max-age=3600",
    )
}

pub async fn root_index_handler(
    State(state): State<HttpState>,
    req_headers: HeaderMap,
) -> Response {
    if let Some(ref dist_dir) = state.remote_dist {
        let index_path = dist_dir.join("index.html");
        if let Ok(bytes) = tokio::fs::read(&index_path).await {
            return cached_bytes_response(
                &req_headers,
                bytes,
                "text/html; charset=utf-8",
                "no-cache",
            );
        }
    }

    let fallback = b"<!doctype html><html><head><meta charset=\"utf-8\"><title>tvOS Core</title></head><body>tvOS Core Phone Remote not mounted.</body></html>".to_vec();
    cached_bytes_response(
        &req_headers,
        fallback,
        "text/html; charset=utf-8",
        "no-cache",
    )
}

pub fn should_disable_cache(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower == "/sw.js"
        || lower.ends_with("/sw.js")
        || lower.ends_with(".js")
        || lower.ends_with(".mjs")
        || lower.ends_with(".css")
        || lower == "/"
        || lower.ends_with("/index.html")
}

pub async fn static_headers_middleware(mut req: Request<Body>, next: Next) -> Response {
    let method = req.method().clone();
    let path = req.uri().path().to_owned();
    let is_static_fallback = method == Method::GET
        && path != "/"
        && path != "/health"
        && path != "/ws"
        && !path.starts_with("/cache/");

    let if_none_match = if is_static_fallback {
        req.headers_mut()
            .remove(header::IF_NONE_MATCH)
            .and_then(|v| v.to_str().ok().map(str::to_owned))
    } else {
        None
    };

    let mut resp = next.run(req).await;
    let disable_cache = should_disable_cache(&path);
    let cache_control = if disable_cache {
        HeaderValue::from_static("no-cache")
    } else {
        resp.headers()
            .get(header::CACHE_CONTROL)
            .cloned()
            .unwrap_or_else(|| HeaderValue::from_static("public, max-age=3600"))
    };

    if is_static_fallback && resp.status() == StatusCode::OK {
        let (mut parts, body) = resp.into_parts();
        if let Ok(bytes) = axum::body::to_bytes(body, MAX_STATIC_ETAG_BYTES).await {
            let etag = compute_etag(&bytes);
            if let Some(ref inm) = if_none_match
                && etag_matches(inm, &etag)
            {
                return not_modified_response(&etag, cache_control);
            }
            if let Ok(val) = HeaderValue::from_str(&etag) {
                parts.headers.insert(header::ETAG, val);
            }
            parts.headers.insert(header::CACHE_CONTROL, cache_control);
            parts.headers.insert(
                header::ACCESS_CONTROL_ALLOW_ORIGIN,
                HeaderValue::from_static("*"),
            );
            return Response::from_parts(parts, Body::from(bytes));
        }
        return Response::from_parts(parts, Body::empty());
    }

    let headers = resp.headers_mut();
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    if disable_cache {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    }
    resp
}

pub fn attach_http_routes(ws_router: Router, state: HttpState) -> Router {
    attach_http_routes_with_proxy(
        ws_router,
        state,
        Vec::new(),
        Arc::new(CurlImageFetcher),
    )
}

pub fn attach_http_routes_with_proxy(
    ws_router: Router,
    state: HttpState,
    image_proxy_allowlist: Vec<String>,
    image_fetcher: Arc<dyn ImageFetcher>,
) -> Router {
    let proxy_runtime = Arc::new(ImageProxyRuntime::new(
        image_proxy_allowlist,
        image_fetcher,
    ));

    let http_router = Router::new()
        .route("/health", get(health_handler))
        .route("/cache/img", get(cache_img_handler))
        .route("/cache/{*path}", get(cache_handler))
        .route("/", get(root_index_handler))
        .with_state(state.clone());

    let combined = ws_router.merge(http_router);

    let with_fallback = if let Some(ref dist_dir) = state.remote_dist {
        if dist_dir.exists() {
            combined
                .fallback_service(ServeDir::new(dist_dir).append_index_html_on_directories(true))
        } else {
            combined
        }
    } else {
        combined
    };

    with_fallback
        .layer(Extension(proxy_runtime))
        .layer(middleware::from_fn(static_headers_middleware))
        .layer(CorsLayer::permissive())
}
