//! Optional LAN PIN authentication, brute-force lockout, session tokens, and TLS config validation.

use std::collections::HashMap;
use std::collections::hash_map::RandomState;
use std::fmt::Write as _;
use std::hash::{BuildHasher, Hasher};
use std::hint::black_box;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::Json;
use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, Method, Request, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const MIN_PIN_LEN: usize = 4;
pub const MAX_PIN_LEN: usize = 8;
pub const DEFAULT_MAX_FAILED_ATTEMPTS: u32 = 5;
pub const DEFAULT_LOCKOUT_SECS: u64 = 300;
pub const DEFAULT_SESSION_TTL_SECS: u64 = 86_400;
pub const PIN_HEADER: &str = "x-zephyr-pin";
pub const TOKEN_HEADER: &str = "x-zephyr-token";

static TOKEN_COUNTER: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Error, PartialEq, Eq)]
pub enum SecurityError {
    #[error("invalid PIN format: {0}")]
    InvalidPinFormat(&'static str),
    #[error("invalid PIN")]
    InvalidPin,
    #[error("too many failed PIN attempts; retry after {retry_after_secs}s")]
    LockedOut { retry_after_secs: u64 },
    #[error("invalid TLS configuration: {0}")]
    InvalidTlsConfig(String),
}

pub fn validate_pin_format(pin: &str) -> Result<(), SecurityError> {
    if !(MIN_PIN_LEN..=MAX_PIN_LEN).contains(&pin.len()) {
        return Err(SecurityError::InvalidPinFormat("PIN must be 4 to 8 ASCII digits"));
    }
    if !pin.bytes().all(|b| b.is_ascii_digit()) {
        return Err(SecurityError::InvalidPinFormat("PIN must contain ASCII digits only"));
    }
    Ok(())
}

pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    let mut diff = u8::from(a.len() != b.len());
    for i in 0..a.len().max(b.len()) {
        let av = a.get(i).copied().unwrap_or(0);
        let bv = b.get(i).copied().unwrap_or(0);
        diff |= black_box(av ^ bv);
    }
    black_box(diff) == 0
}

#[derive(Debug, Clone)]
pub struct PinPolicy {
    pub max_failed_attempts: u32,
    pub lockout_duration: Duration,
    pub session_ttl: Duration,
}

impl Default for PinPolicy {
    fn default() -> Self {
        Self {
            max_failed_attempts: DEFAULT_MAX_FAILED_ATTEMPTS,
            lockout_duration: Duration::from_secs(DEFAULT_LOCKOUT_SECS),
            session_ttl: Duration::from_secs(DEFAULT_SESSION_TTL_SECS),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionToken {
    pub token: String,
    pub expires_in_secs: u64,
}

#[derive(Debug, Default)]
struct AttemptRecord {
    failures: u32,
    locked_until: Option<Instant>,
}

#[derive(Debug, Default)]
struct GuardState {
    attempts: HashMap<String, AttemptRecord>,
    sessions: HashMap<String, Instant>,
}

pub struct PinGuard {
    pin: String,
    policy: PinPolicy,
    state: Mutex<GuardState>,
}

impl PinGuard {
    pub fn new(pin: impl Into<String>, policy: PinPolicy) -> Result<Self, SecurityError> {
        let pin = pin.into();
        validate_pin_format(&pin)?;
        if policy.max_failed_attempts == 0 {
            return Err(SecurityError::InvalidPinFormat("max_failed_attempts must be >= 1"));
        }
        Ok(Self { pin, policy, state: Mutex::new(GuardState::default()) })
    }

    pub fn verify_pin(&self, client_key: &str, candidate: &str) -> Result<SessionToken, SecurityError> {
        self.verify_pin_at(client_key, candidate, Instant::now())
    }

    pub fn verify_pin_at(
        &self,
        client_key: &str,
        candidate: &str,
        now: Instant,
    ) -> Result<SessionToken, SecurityError> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.sessions.retain(|_, exp| *exp > now);

        if let Some(rec) = state.attempts.get_mut(client_key)
            && let Some(until) = rec.locked_until
        {
            if until > now {
                return Err(SecurityError::LockedOut {
                    retry_after_secs: until.saturating_duration_since(now).as_secs().max(1),
                });
            }
            rec.failures = 0;
            rec.locked_until = None;
        }

        if constant_time_eq(self.pin.as_bytes(), candidate.as_bytes()) {
            state.attempts.remove(client_key);
            let token = generate_session_token();
            state.sessions.insert(token.clone(), now + self.policy.session_ttl);
            return Ok(SessionToken { token, expires_in_secs: self.policy.session_ttl.as_secs() });
        }

        let rec = state.attempts.entry(client_key.to_owned()).or_default();
        rec.failures = rec.failures.saturating_add(1);
        if rec.failures >= self.policy.max_failed_attempts {
            rec.locked_until = Some(now + self.policy.lockout_duration);
            return Err(SecurityError::LockedOut {
                retry_after_secs: self.policy.lockout_duration.as_secs().max(1),
            });
        }
        Err(SecurityError::InvalidPin)
    }

    pub fn validate_session_token(&self, token: &str) -> bool {
        self.validate_session_token_at(token, Instant::now())
    }

    pub fn validate_session_token_at(&self, token: &str, now: Instant) -> bool {
        if token.is_empty() {
            return false;
        }
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut matched = false;
        for (stored, exp) in &state.sessions {
            if *exp > now && constant_time_eq(stored.as_bytes(), token.as_bytes()) {
                matched = true;
            }
        }
        matched
    }

    pub fn revoke_session_token(&self, token: &str) -> bool {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).sessions.remove(token).is_some()
    }

    pub fn is_locked_out_at(&self, client_key: &str, now: Instant) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .attempts
            .get(client_key)
            .and_then(|r| r.locked_until)
            .is_some_and(|until| until > now)
    }
}

fn generate_session_token() -> String {
    let mut bytes = [0u8; 32];
    let ok = std::fs::File::open("/dev/urandom")
        .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut bytes))
        .is_ok();
    if !ok {
        let seq = TOKEN_COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        for chunk in bytes.as_chunks_mut::<8>().0 {
            let mut h = RandomState::new().build_hasher();
            h.write_u64(seq);
            h.write_u128(nanos);
            chunk.copy_from_slice(&h.finish().to_le_bytes());
        }
    }
    let mut out = String::with_capacity(64);
    for b in bytes {
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TlsConfig {
    pub cert_path: PathBuf,
    pub key_path: PathBuf,
}

impl TlsConfig {
    pub fn validate(&self) -> Result<(), SecurityError> {
        let cert = read_pem_file(&self.cert_path, "certificate")?;
        if !cert.contains("-----BEGIN CERTIFICATE-----") || !cert.contains("-----END CERTIFICATE-----") {
            return Err(SecurityError::InvalidTlsConfig("certificate missing PEM markers".to_owned()));
        }
        let key = read_pem_file(&self.key_path, "private key")?;
        if !key.contains("-----BEGIN ") || !key.contains("PRIVATE KEY-----") {
            return Err(SecurityError::InvalidTlsConfig("private key missing PEM markers".to_owned()));
        }
        Ok(())
    }
}

fn read_pem_file(path: &PathBuf, label: &str) -> Result<String, SecurityError> {
    if path.as_os_str().is_empty() {
        return Err(SecurityError::InvalidTlsConfig(format!("{label} path is empty")));
    }
    let meta = std::fs::metadata(path)
        .map_err(|e| SecurityError::InvalidTlsConfig(format!("cannot stat {label}: {e}")))?;
    if !meta.is_file() {
        return Err(SecurityError::InvalidTlsConfig(format!("{label} is not a regular file")));
    }
    std::fs::read_to_string(path)
        .map_err(|e| SecurityError::InvalidTlsConfig(format!("cannot read {label}: {e}")))
}

#[derive(Clone, Default)]
pub struct SecurityConfig {
    pub pin_guard: Option<Arc<PinGuard>>,
    pub tls: Option<TlsConfig>,
}

#[derive(Deserialize)]
struct PinAuthRequest {
    pin: String,
}

fn client_key_from_headers(headers: &HeaderMap) -> String {
    headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(',').next())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("lan")
        .to_owned()
}

fn extract_token(headers: &HeaderMap, query: Option<&str>) -> Option<String> {
    if let Some(auth) = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok())
        && let Some(tok) = auth.strip_prefix("Bearer ").or_else(|| auth.strip_prefix("bearer "))
        && !tok.trim().is_empty()
    {
        return Some(tok.trim().to_owned());
    }
    if let Some(tok) = headers.get(TOKEN_HEADER).and_then(|v| v.to_str().ok()).map(str::trim)
        && !tok.is_empty()
    {
        return Some(tok.to_owned());
    }
    query?.split('&').find_map(|p| {
        let (k, v) = p.split_once('=')?;
        (k == "token" && !v.is_empty()).then(|| v.to_owned())
    })
}

fn unauthorized() -> Response {
    let mut r = (StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
    r.headers_mut().insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer realm=\"zephyr\""));
    r
}

fn locked_out(retry_after_secs: u64) -> Response {
    let mut r = (StatusCode::TOO_MANY_REQUESTS, "Too many failed PIN attempts").into_response();
    if let Ok(v) = HeaderValue::from_str(&retry_after_secs.to_string()) {
        r.headers_mut().insert(header::RETRY_AFTER, v);
    }
    r
}

pub async fn auth_pin_handler(
    State(guard): State<Arc<PinGuard>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let pin = headers
        .get(PIN_HEADER)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| serde_json::from_slice::<PinAuthRequest>(&body).ok().map(|r| r.pin));
    let Some(pin) = pin else {
        return unauthorized();
    };
    match guard.verify_pin(&client_key_from_headers(&headers), &pin) {
        Ok(session) => (StatusCode::OK, Json(session)).into_response(),
        Err(SecurityError::LockedOut { retry_after_secs }) => locked_out(retry_after_secs),
        Err(_) => unauthorized(),
    }
}

pub async fn pin_auth_middleware(
    State(guard): State<Arc<PinGuard>>,
    req: Request<Body>,
    next: Next,
) -> Response {
    if req.method() == Method::OPTIONS {
        return next.run(req).await;
    }
    let path = req.uri().path();
    if path == "/health" || path == "/auth/pin" {
        return next.run(req).await;
    }
    if let Some(tok) = extract_token(req.headers(), req.uri().query())
        && guard.validate_session_token(&tok)
    {
        return next.run(req).await;
    }
    if let Some(pin) = req.headers().get(PIN_HEADER).and_then(|v| v.to_str().ok()).map(str::trim)
        && !pin.is_empty()
    {
        return match guard.verify_pin(&client_key_from_headers(req.headers()), pin) {
            Ok(_) => next.run(req).await,
            Err(SecurityError::LockedOut { retry_after_secs }) => locked_out(retry_after_secs),
            Err(_) => unauthorized(),
        };
    }
    unauthorized()
}
