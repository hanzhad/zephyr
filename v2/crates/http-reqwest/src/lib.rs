//! Sole `reqwest` HTTP transport adapter for Zephyr V2 (`http-reqwest`).
//!
//! Security properties:
//! - Uses `rustls-tls` without a cookie store (`cookies` feature disabled in
//!   workspace `reqwest` dependency).
//! - Rejects loopback, RFC 1918 private, link-local / cloud metadata,
//!   unspecified, CGNAT, multicast, broadcast, and IPv4-mapped IPv6 targets
//!   via [`validate_ip_ssrf`] both for literal URLs and inside
//!   `SsrfSafeResolver` at connect time (preventing DNS rebinding TOCTOU).
//! - Handles redirects manually (`Policy::none()` on the inner client) so that
//!   [`should_strip_sensitive_headers`] strips `Authorization`,
//!   `Proxy-Authorization`, and `Cookie` on cross-origin redirects, and
//!   `strip_body_headers` strips stale body headers when rewriting to `GET`.
//! - Supports request timeouts and prompt in-flight cancellation via
//!   [`ReqwestTransport::cancel`].

use http_port::{HttpError, HttpMethod, HttpRequest, HttpResponse, HttpTransport};
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::redirect::Policy;
use reqwest::{Client, Method, Url};
use std::future::Future;
use std::io;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::runtime::{Builder as RuntimeBuilder, Runtime};
use tokio::sync::watch;

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_REDIRECTS: usize = 10;

/// Checks whether `ip` is safe to contact under SSRF protection rules.
///
/// Rejects loopback, private (RFC 1918 / ULA), link-local (including cloud
/// metadata `169.254.169.254`), unspecified, multicast, broadcast, CGNAT
/// (`100.64.0.0/10`), and IPv4-mapped IPv6 addresses wrapping blocked IPv4s.
pub fn validate_ip_ssrf(ip: IpAddr) -> Result<(), HttpError> {
    match ip {
        IpAddr::V4(v4) => {
            let octets = v4.octets();
            let is_cgnat = octets[0] == 100 && (octets[1] & 0xc0) == 64;
            let blocked_reason = if v4.is_loopback() {
                Some("loopback IPv4 address")
            } else if v4.is_private() {
                Some("private RFC 1918 IPv4 address")
            } else if v4.is_link_local() {
                Some("link-local IPv4 address")
            } else if v4.is_unspecified() {
                Some("unspecified IPv4 address")
            } else if v4.is_broadcast() {
                Some("broadcast IPv4 address")
            } else if v4.is_multicast() {
                Some("multicast IPv4 address")
            } else if is_cgnat {
                Some("carrier-grade NAT IPv4 address")
            } else {
                None
            };
            if let Some(reason) = blocked_reason {
                return Err(HttpError::SsrfBlocked {
                    reason: format!("{reason}: {v4}"),
                });
            }
            Ok(())
        }
        IpAddr::V6(v6) => {
            if let Some(mapped_v4) = v6.to_ipv4_mapped() {
                return validate_ip_ssrf(IpAddr::V4(mapped_v4));
            }
            let first = v6.segments()[0];
            let is_ula = (first & 0xfe00) == 0xfc00;
            let is_link_local = (first & 0xffc0) == 0xfe80;
            let blocked_reason = if v6.is_loopback() {
                Some("loopback IPv6 address")
            } else if v6.is_unspecified() {
                Some("unspecified IPv6 address")
            } else if v6.is_multicast() {
                Some("multicast IPv6 address")
            } else if is_ula {
                Some("unique-local IPv6 address")
            } else if is_link_local {
                Some("link-local IPv6 address")
            } else {
                None
            };
            if let Some(reason) = blocked_reason {
                return Err(HttpError::SsrfBlocked {
                    reason: format!("{reason}: {v6}"),
                });
            }
            Ok(())
        }
    }
}

/// Returns `true` when sensitive headers (`Authorization`,
/// `Proxy-Authorization`, `Cookie`) must be stripped on a redirect from
/// `from_url` to `to_url`.
///
/// Any change in scheme, host, or effective port (respecting default ports 80
/// for `http` and 443 for `https`) triggers header stripping. Malformed URLs
/// fail closed and return `true`.
pub fn should_strip_sensitive_headers(from_url: &str, to_url: &str) -> bool {
    let (Ok(from), Ok(to)) = (Url::parse(from_url), Url::parse(to_url)) else {
        return true;
    };

    let same_scheme = from.scheme().eq_ignore_ascii_case(to.scheme());
    let same_host = match (from.host_str(), to.host_str()) {
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        _ => false,
    };
    let same_port = from.port_or_known_default() == to.port_or_known_default();

    !(same_scheme && same_host && same_port)
}

fn validate_url_ssrf(raw_url: &str) -> Result<Url, HttpError> {
    let url = Url::parse(raw_url).map_err(|err| HttpError::SsrfBlocked {
        reason: format!("invalid URL: {err}"),
    })?;

    match url.scheme() {
        "http" | "https" => {}
        other => {
            return Err(HttpError::SsrfBlocked {
                reason: format!("disallowed scheme: {other}"),
            });
        }
    }

    let host_str = url.host_str().ok_or_else(|| HttpError::SsrfBlocked {
        reason: "URL missing host".into(),
    })?;
    let trimmed_host = host_str
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(host_str);

    if let Ok(ip) = trimmed_host.parse::<IpAddr>() {
        validate_ip_ssrf(ip)?;
    }

    Ok(url)
}

fn validate_resolved_addrs(host: &str, addrs: Vec<SocketAddr>) -> io::Result<Vec<SocketAddr>> {
    if addrs.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("DNS resolution returned no addresses for {host}"),
        ));
    }

    for addr in &addrs {
        validate_ip_ssrf(addr.ip()).map_err(|err| {
            io::Error::new(io::ErrorKind::PermissionDenied, err.to_string())
        })?;
    }

    Ok(addrs)
}

/// Custom `reqwest::dns::Resolve` implementation that validates every resolved
/// IP address via [`validate_ip_ssrf`] before returning it to the connector,
/// eliminating DNS rebinding TOCTOU between validation and connect.
struct SsrfSafeResolver;

impl Resolve for SsrfSafeResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_string();
        Box::pin(async move {
            let addrs = tokio::task::spawn_blocking(move || -> io::Result<Vec<SocketAddr>> {
                let raw = (host.as_str(), 0).to_socket_addrs()?.collect();
                validate_resolved_addrs(&host, raw)
            })
            .await
            .map_err(|err| io::Error::other(format!("DNS task join error: {err}")))??;

            let iter: Addrs = Box::new(addrs.into_iter());
            Ok(iter)
        })
    }
}

fn is_sensitive_header(name: &str) -> bool {
    name.eq_ignore_ascii_case("authorization")
        || name.eq_ignore_ascii_case("proxy-authorization")
        || name.eq_ignore_ascii_case("cookie")
}

fn strip_body_headers(headers: &mut Vec<(String, String)>) {
    headers.retain(|(name, _)| {
        !name.eq_ignore_ascii_case("content-length")
            && !name.eq_ignore_ascii_case("content-type")
            && !name.eq_ignore_ascii_case("transfer-encoding")
            && !name.eq_ignore_ascii_case("content-encoding")
    });
}

fn rewrite_redirect_request(status: u16, request: &mut HttpRequest) {
    if status == 303
        || ((status == 301 || status == 302)
            && !matches!(request.method, HttpMethod::Get | HttpMethod::Head))
    {
        request.method = HttpMethod::Get;
        request.body.clear();
        strip_body_headers(&mut request.headers);
    }
}

fn map_method(method: HttpMethod) -> Method {
    match method {
        HttpMethod::Get => Method::GET,
        HttpMethod::Post => Method::POST,
        HttpMethod::Put => Method::PUT,
        HttpMethod::Delete => Method::DELETE,
        HttpMethod::Head => Method::HEAD,
    }
}

fn is_redirect_status(status: u16) -> bool {
    matches!(status, 301 | 302 | 303 | 307 | 308)
}

async fn await_or_cancel<T>(
    fut: impl Future<Output = T>,
    cancel_rx: &mut watch::Receiver<bool>,
) -> Result<T, HttpError> {
    tokio::select! {
        biased;
        _ = cancel_rx.wait_for(|&cancelled| cancelled) => Err(HttpError::Cancelled),
        output = fut => Ok(output),
    }
}

fn map_reqwest_error(err: reqwest::Error, cancelled: bool) -> HttpError {
    if cancelled {
        return HttpError::Cancelled;
    }
    if err.is_timeout() {
        return HttpError::Timeout;
    }
    let mut source = std::error::Error::source(&err);
    while let Some(cause) = source {
        if let Some(io_err) = cause.downcast_ref::<io::Error>() {
            if io_err.kind() == io::ErrorKind::PermissionDenied {
                return HttpError::SsrfBlocked {
                    reason: io_err.to_string(),
                };
            }
        }
        source = cause.source();
    }
    HttpError::Transport {
        message: err.to_string(),
    }
}

/// Sync-facing `HttpTransport` backed by `reqwest::Client` (`rustls-tls`).
pub struct ReqwestTransport {
    client: Client,
    runtime: Mutex<Runtime>,
    cancelled: Arc<AtomicBool>,
    cancel_tx: watch::Sender<bool>,
}

impl ReqwestTransport {
    /// Creates a new transport with `rustls-tls`, no cookie store, SSRF-safe
    /// DNS resolution, manual redirect handling for header stripping, and a
    /// default timeout.
    pub fn new() -> Result<Self, HttpError> {
        let client = Client::builder()
            .dns_resolver(Arc::new(SsrfSafeResolver))
            .redirect(Policy::none())
            .timeout(DEFAULT_TIMEOUT)
            .build()
            .map_err(|err| HttpError::Transport {
                message: format!("failed to build reqwest client: {err}"),
            })?;

        let runtime = RuntimeBuilder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|err| HttpError::Transport {
                message: format!("failed to build tokio runtime: {err}"),
            })?;

        let (cancel_tx, _) = watch::channel(false);

        Ok(Self {
            client,
            runtime: Mutex::new(runtime),
            cancelled: Arc::new(AtomicBool::new(false)),
            cancel_tx,
        })
    }

    /// Cancels in-flight and subsequent requests on this transport instance.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        let _ = self.cancel_tx.send_replace(true);
    }

    /// Returns whether cancellation has been requested.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    /// Returns a clone of the cooperative cancellation flag.
    pub fn cancel_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.cancelled)
    }

    async fn send_with_redirects(&self, mut request: HttpRequest) -> Result<HttpResponse, HttpError> {
        let mut cancel_rx = self.cancel_tx.subscribe();

        for hop in 0..=MAX_REDIRECTS {
            if self.is_cancelled() {
                return Err(HttpError::Cancelled);
            }

            let current_url = validate_url_ssrf(&request.url)?;
            let mut builder = self
                .client
                .request(map_method(request.method), current_url.clone());

            for (name, value) in &request.headers {
                builder = builder.header(name.as_str(), value.as_str());
            }
            if !request.body.is_empty() {
                builder = builder.body(request.body.clone());
            }

            let response = await_or_cancel(builder.send(), &mut cancel_rx)
                .await?
                .map_err(|err| map_reqwest_error(err, self.is_cancelled()))?;

            let status = response.status().as_u16();
            if is_redirect_status(status) {
                if hop == MAX_REDIRECTS {
                    return Err(HttpError::Transport {
                        message: format!("exceeded maximum redirect limit ({MAX_REDIRECTS})"),
                    });
                }
                let Some(location) = response
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .and_then(|v| v.to_str().ok())
                else {
                    return self.collect_response(status, response, &mut cancel_rx).await;
                };

                let next_url = current_url
                    .join(location)
                    .map_err(|err| HttpError::SsrfBlocked {
                        reason: format!("invalid redirect location: {err}"),
                    })?;

                if should_strip_sensitive_headers(current_url.as_str(), next_url.as_str()) {
                    request.headers.retain(|(name, _)| !is_sensitive_header(name));
                }

                rewrite_redirect_request(status, &mut request);
                request.url = next_url.to_string();
                continue;
            }

            return self.collect_response(status, response, &mut cancel_rx).await;
        }

        Err(HttpError::Transport {
            message: "redirect loop terminated unexpectedly".into(),
        })
    }

    async fn collect_response(
        &self,
        status: u16,
        response: reqwest::Response,
        cancel_rx: &mut watch::Receiver<bool>,
    ) -> Result<HttpResponse, HttpError> {
        let headers = response
            .headers()
            .iter()
            .filter_map(|(k, v)| v.to_str().ok().map(|s| (k.as_str().to_string(), s.to_string())))
            .collect();

        let body = await_or_cancel(response.bytes(), cancel_rx)
            .await?
            .map_err(|err| map_reqwest_error(err, self.is_cancelled()))?
            .to_vec();

        Ok(HttpResponse {
            status,
            headers,
            body,
        })
    }
}

impl HttpTransport for ReqwestTransport {
    fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        if self.is_cancelled() {
            return Err(HttpError::Cancelled);
        }

        // Validate initial URL synchronously before acquiring runtime lock so
        // blocked literals fail immediately without touching the runtime.
        let _ = validate_url_ssrf(&request.url)?;

        let runtime = self.runtime.lock().map_err(|_| HttpError::Transport {
            message: "runtime mutex poisoned".into(),
        })?;
        runtime.block_on(self.send_with_redirects(request))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn resolver_rejects_private_and_mixed_addrs_and_allows_public() {
        let loopback: SocketAddr = "127.0.0.1:80".parse().unwrap();
        let private: SocketAddr = "10.0.0.1:443".parse().unwrap();
        let metadata: SocketAddr = "169.254.169.254:80".parse().unwrap();
        let public: SocketAddr = "93.184.216.34:443".parse().unwrap();

        for blocked in [vec![loopback], vec![private], vec![metadata], vec![public, loopback]] {
            let err = validate_resolved_addrs("rebind.example", blocked).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        }

        let empty_err = validate_resolved_addrs("empty.example", vec![]).unwrap_err();
        assert_eq!(empty_err.kind(), io::ErrorKind::NotFound);

        let allowed = validate_resolved_addrs("public.example", vec![public]).unwrap();
        assert_eq!(allowed, vec![public]);
    }

    #[test]
    fn ssrf_safe_resolver_rejects_loopback_name_on_resolve() {
        let rt = RuntimeBuilder::new_current_thread().enable_all().build().unwrap();
        let resolver = SsrfSafeResolver;
        let name: Name = "127.0.0.1".parse().unwrap();
        let result = rt.block_on(resolver.resolve(name));
        assert!(result.is_err());
    }

    #[test]
    fn cancel_aborts_stalled_in_flight_future_promptly() {
        let transport = Arc::new(ReqwestTransport::new().unwrap());
        let mut cancel_rx = transport.cancel_tx.subscribe();
        let rt = RuntimeBuilder::new_current_thread().enable_all().build().unwrap();

        let canceller = Arc::clone(&transport);
        let handle = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            canceller.cancel();
        });

        let start = Instant::now();
        let result = rt.block_on(await_or_cancel(std::future::pending::<()>(), &mut cancel_rx));
        let elapsed = start.elapsed();
        handle.join().unwrap();

        assert_eq!(result, Err(HttpError::Cancelled));
        assert!(
            elapsed < Duration::from_secs(2),
            "cancellation took too long: {elapsed:?}"
        );
    }

    #[test]
    fn cancel_returns_immediately_when_already_cancelled() {
        let transport = ReqwestTransport::new().unwrap();
        transport.cancel();
        let mut cancel_rx = transport.cancel_tx.subscribe();
        let rt = RuntimeBuilder::new_current_thread().enable_all().build().unwrap();
        let result = rt.block_on(await_or_cancel(std::future::pending::<()>(), &mut cancel_rx));
        assert_eq!(result, Err(HttpError::Cancelled));
    }

    #[test]
    fn strip_body_headers_and_redirect_rewrite_remove_all_four_headers() {
        let mut headers = vec![
            ("Content-Length".into(), "42".into()),
            ("content-type".into(), "application/json".into()),
            ("TRANSFER-ENCODING".into(), "chunked".into()),
            ("Content-Encoding".into(), "gzip".into()),
            ("Accept".into(), "application/json".into()),
            ("X-Custom".into(), "keep".into()),
        ];

        strip_body_headers(&mut headers);
        assert_eq!(
            headers,
            vec![
                ("Accept".into(), "application/json".into()),
                ("X-Custom".into(), "keep".into()),
            ]
        );

        for (status, method) in [
            (303, HttpMethod::Post),
            (302, HttpMethod::Put),
            (301, HttpMethod::Delete),
        ] {
            let mut req = HttpRequest::new(method, "https://example.com/submit");
            req.body = b"payload".to_vec();
            req.headers = vec![
                ("Content-Length".into(), "7".into()),
                ("Content-Type".into(), "text/plain".into()),
                ("Transfer-Encoding".into(), "chunked".into()),
                ("Content-Encoding".into(), "br".into()),
                ("Accept".into(), "*/*".into()),
            ];
            rewrite_redirect_request(status, &mut req);
            assert_eq!(req.method, HttpMethod::Get);
            assert!(req.body.is_empty());
            assert_eq!(req.headers, vec![("Accept".into(), "*/*".into())]);
        }

        let mut preserved = HttpRequest::new(HttpMethod::Post, "https://example.com/keep");
        preserved.body = b"payload".to_vec();
        preserved.headers = vec![("Content-Type".into(), "text/plain".into())];
        rewrite_redirect_request(307, &mut preserved);
        assert_eq!(preserved.method, HttpMethod::Post);
        assert_eq!(preserved.body, b"payload".to_vec());
        assert_eq!(
            preserved.headers,
            vec![("Content-Type".into(), "text/plain".into())]
        );
    }
}
