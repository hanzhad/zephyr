//! Zero-dependency HTTP transport port and host-allowlist policy enforcement.

use std::error::Error;
use std::fmt;

#[cfg(feature = "fake")]
pub mod fake;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HttpMethod {
    Get,
    Post,
    Put,
    Delete,
    Head,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpRequest {
    pub method: HttpMethod,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpRequest {
    pub fn new(method: HttpMethod, url: impl Into<String>) -> Self {
        Self {
            method,
            url: url.into(),
            headers: Vec::new(),
            body: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn new(status: u16, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: body.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HttpError {
    HostDenied { host: String },
    SsrfBlocked { reason: String },
    Timeout,
    Cancelled,
    Transport { message: String },
}

impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HostDenied { host } => write!(f, "host denied by policy: {host}"),
            Self::SsrfBlocked { reason } => write!(f, "request blocked by SSRF guard: {reason}"),
            Self::Timeout => f.write_str("HTTP request timed out"),
            Self::Cancelled => f.write_str("HTTP request cancelled"),
            Self::Transport { message } => write!(f, "HTTP transport error: {message}"),
        }
    }
}

impl Error for HttpError {}

pub trait HttpTransport: Send + Sync {
    fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError>;
}

#[derive(Clone, Debug, Default)]
pub struct HostPolicy {
    exact_hosts: Vec<String>,
    wildcard_suffixes: Vec<String>,
}

impl HostPolicy {
    pub fn from_allowed_hosts<I, S>(rules: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut exact_hosts = Vec::new();
        let mut wildcard_suffixes = Vec::new();

        for rule in rules {
            let normalized = rule.into().trim().to_ascii_lowercase();
            if let Some(suffix) = normalized.strip_prefix("*.") {
                if !suffix.is_empty() && !suffix.starts_with('.') {
                    wildcard_suffixes.push(format!(".{suffix}"));
                }
            } else if !normalized.is_empty() {
                exact_hosts.push(normalized);
            }
        }

        Self {
            exact_hosts,
            wildcard_suffixes,
        }
    }

    pub fn check_url(&self, url: &str) -> Result<String, HttpError> {
        let host = extract_normalized_host(url)?;
        if self.matches_host(&host) {
            Ok(host)
        } else {
            Err(HttpError::HostDenied { host })
        }
    }

    pub fn allows_url(&self, url: &str) -> bool {
        self.check_url(url).is_ok()
    }

    fn matches_host(&self, host: &str) -> bool {
        self.exact_hosts.iter().any(|allowed| allowed == host)
            || self
                .wildcard_suffixes
                .iter()
                .any(|suffix| host.ends_with(suffix.as_str()) && host.len() > suffix.len())
    }
}

fn extract_normalized_host(url: &str) -> Result<String, HttpError> {
    if url.is_empty() {
        return Err(HttpError::SsrfBlocked {
            reason: "empty URL".into(),
        });
    }

    let Some((scheme, rest)) = url.split_once("://") else {
        return Err(HttpError::SsrfBlocked {
            reason: "malformed URL missing scheme separator".into(),
        });
    };

    let scheme_lower = scheme.to_ascii_lowercase();
    if scheme_lower != "http" && scheme_lower != "https" {
        return Err(HttpError::SsrfBlocked {
            reason: format!("disallowed scheme: {scheme_lower}"),
        });
    }

    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() {
        return Err(HttpError::SsrfBlocked {
            reason: "empty host".into(),
        });
    }

    if authority
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '\\' | '%' | '@'))
    {
        return Err(HttpError::SsrfBlocked {
            reason: "malformed host authority".into(),
        });
    }

    let raw_host = if let Some(after_bracket) = authority.strip_prefix('[') {
        let Some((ipv6, trailing)) = after_bracket.split_once(']') else {
            return Err(HttpError::SsrfBlocked {
                reason: "malformed IPv6 host".into(),
            });
        };
        validate_optional_port(trailing)?;
        if ipv6.is_empty() || !ipv6.chars().all(|c| c.is_ascii_hexdigit() || c == ':' || c == '.') {
            return Err(HttpError::SsrfBlocked {
                reason: "malformed IPv6 host".into(),
            });
        }
        ipv6
    } else if let Some((host, port)) = authority.split_once(':') {
        if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
            return Err(HttpError::SsrfBlocked {
                reason: "malformed port".into(),
            });
        }
        validate_hostname(host)?;
        host
    } else {
        validate_hostname(authority)?;
        authority
    };

    let host = raw_host.to_ascii_lowercase();
    if host.is_empty() || host.starts_with('.') {
        return Err(HttpError::SsrfBlocked {
            reason: "malformed host".into(),
        });
    }

    Ok(host)
}

fn validate_hostname(host: &str) -> Result<(), HttpError> {
    if host.is_empty()
        || host.starts_with('.')
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
    {
        return Err(HttpError::SsrfBlocked {
            reason: "malformed host".into(),
        });
    }
    Ok(())
}

fn validate_optional_port(trailing: &str) -> Result<(), HttpError> {
    if trailing.is_empty() {
        return Ok(());
    }
    let Some(port) = trailing.strip_prefix(':') else {
        return Err(HttpError::SsrfBlocked {
            reason: "malformed host authority".into(),
        });
    };
    if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
        return Err(HttpError::SsrfBlocked {
            reason: "malformed port".into(),
        });
    }
    Ok(())
}

pub struct HostScopedHttp<T: HttpTransport> {
    inner: T,
    policy: HostPolicy,
}

impl<T: HttpTransport> HostScopedHttp<T> {
    pub fn new(inner: T, policy: HostPolicy) -> Self {
        Self { inner, policy }
    }

    pub fn policy(&self) -> &HostPolicy {
        &self.policy
    }

    pub fn inner(&self) -> &T {
        &self.inner
    }
}

impl<T: HttpTransport> HttpTransport for HostScopedHttp<T> {
    fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        self.policy.check_url(&request.url)?;
        self.inner.send(request)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct CountingTransport {
        calls: AtomicUsize,
    }

    impl CountingTransport {
        fn new() -> Self {
            Self {
                calls: AtomicUsize::new(0),
            }
        }

        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    impl HttpTransport for CountingTransport {
        fn send(&self, _request: HttpRequest) -> Result<HttpResponse, HttpError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(HttpResponse::new(200, Vec::new()))
        }
    }

    #[test]
    fn blocks_host_confusion_ssrf_urls_before_transport() {
        let policy = HostPolicy::from_allowed_hosts(["*.example.com"]);
        let client = HostScopedHttp::new(CountingTransport::new(), policy);

        let malicious_urls = [
            "https://evil.com\\.api.example.com/",
            "https://evil.com%2f.api.example.com/",
            "https://evil.com\x00.api.example.com/",
            "https:// api.example.com/",
            "https://api.example.com\t/",
        ];

        for url in malicious_urls {
            let err = client
                .send(HttpRequest::new(HttpMethod::Get, url))
                .expect_err("expected SsrfBlocked");
            assert!(
                matches!(err, HttpError::SsrfBlocked { .. }),
                "expected SsrfBlocked for {url:?}, got {err:?}"
            );
        }

        assert_eq!(client.inner().calls(), 0);
    }

    #[test]
    fn allows_valid_ipv6_and_hostname_literals() {
        let policy = HostPolicy::from_allowed_hosts(["::1", "api.example.com"]);
        let client = HostScopedHttp::new(CountingTransport::new(), policy);

        assert!(client
            .send(HttpRequest::new(HttpMethod::Get, "https://[::1]:8443/health"))
            .is_ok());
        assert!(client
            .send(HttpRequest::new(
                HttpMethod::Get,
                "https://API.example.com:443/v1"
            ))
            .is_ok());
        assert_eq!(client.inner().calls(), 2);
    }
}
