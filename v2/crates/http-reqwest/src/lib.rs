//! Sole `reqwest` HTTP transport adapter for Zephyr V2 (`http-reqwest`).
//!
//! Security properties:
//! - Uses `rustls-tls` without a cookie store (`cookies` feature disabled in
//!   workspace `reqwest` dependency).
//! - Rejects loopback, RFC 1918 private, link-local / cloud metadata,
//!   unspecified, CGNAT, multicast, broadcast, and IPv4-mapped IPv6 targets
//!   via [`validate_ip_ssrf`] on initial requests and every redirect hop.
//! - Handles redirects manually (`Policy::none()` on the inner client) so that
//!   [`should_strip_sensitive_headers`] strips `Authorization`,
//!   `Proxy-Authorization`, and `Cookie` on cross-origin redirects.
//! - Supports request timeouts and cooperative cancellation via
//!   [`ReqwestTransport::cancel`].

use http_port::{HttpError, HttpMethod, HttpRequest, HttpResponse, HttpTransport};
use reqwest::redirect::Policy;
use reqwest::{Client, Method, Url};
use std::net::{IpAddr, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::runtime::{Builder as RuntimeBuilder, Runtime};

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
        return Ok(url);
    }

    let port = url.port_or_known_default().unwrap_or(80);
    let addrs = (trimmed_host, port)
        .to_socket_addrs()
        .map_err(|err| HttpError::Transport {
            message: format!("DNS resolution failed for {trimmed_host}: {err}"),
        })?;

    let mut resolved_any = false;
    for addr in addrs {
        resolved_any = true;
        validate_ip_ssrf(addr.ip())?;
    }

    if !resolved_any {
        return Err(HttpError::Transport {
            message: format!("DNS resolution returned no addresses for {trimmed_host}"),
        });
    }

    Ok(url)
}

fn is_sensitive_header(name: &str) -> bool {
    name.eq_ignore_ascii_case("authorization")
        || name.eq_ignore_ascii_case("proxy-authorization")
        || name.eq_ignore_ascii_case("cookie")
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

/// Sync-facing `HttpTransport` backed by `reqwest::Client` (`rustls-tls`).
pub struct ReqwestTransport {
    client: Client,
    runtime: Mutex<Runtime>,
    cancelled: Arc<AtomicBool>,
}

impl ReqwestTransport {
    /// Creates a new transport with `rustls-tls`, no cookie store, manual
    /// redirect handling for cross-origin header stripping, and a default
    /// timeout.
    pub fn new() -> Result<Self, HttpError> {
        let client = Client::builder()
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

        Ok(Self {
            client,
            runtime: Mutex::new(runtime),
            cancelled: Arc::new(AtomicBool::new(false)),
        })
    }

    /// Cancels in-flight and subsequent requests on this transport instance.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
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

            let response = builder.send().await.map_err(|err| {
                if self.is_cancelled() {
                    HttpError::Cancelled
                } else if err.is_timeout() {
                    HttpError::Timeout
                } else {
                    HttpError::Transport {
                        message: err.to_string(),
                    }
                }
            })?;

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
                    return self.collect_response(status, response).await;
                };

                let next_url = current_url
                    .join(location)
                    .map_err(|err| HttpError::SsrfBlocked {
                        reason: format!("invalid redirect location: {err}"),
                    })?;

                if should_strip_sensitive_headers(current_url.as_str(), next_url.as_str()) {
                    request.headers.retain(|(name, _)| !is_sensitive_header(name));
                }

                if status == 303
                    || ((status == 301 || status == 302)
                        && !matches!(request.method, HttpMethod::Get | HttpMethod::Head))
                {
                    request.method = HttpMethod::Get;
                    request.body.clear();
                }

                request.url = next_url.to_string();
                continue;
            }

            return self.collect_response(status, response).await;
        }

        Err(HttpError::Transport {
            message: "redirect loop terminated unexpectedly".into(),
        })
    }

    async fn collect_response(
        &self,
        status: u16,
        response: reqwest::Response,
    ) -> Result<HttpResponse, HttpError> {
        let headers = response
            .headers()
            .iter()
            .filter_map(|(k, v)| v.to_str().ok().map(|s| (k.as_str().to_string(), s.to_string())))
            .collect();

        let body = response
            .bytes()
            .await
            .map_err(|err| {
                if self.is_cancelled() {
                    HttpError::Cancelled
                } else if err.is_timeout() {
                    HttpError::Timeout
                } else {
                    HttpError::Transport {
                        message: err.to_string(),
                    }
                }
            })?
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
