use thiserror::Error;
use tvos_protocol::SecretRefused;

#[derive(Debug, Error)]
pub enum PluginError {
    #[error("invalid plugin manifest: {0}")]
    InvalidManifest(String),
    #[error("invalid Zero-UI mode: {0}")]
    InvalidZeroUiMode(String),
    #[error("resource cap exceeded: {0}")]
    ResourceCapExceeded(String),
    #[error(transparent)]
    SecretRefused(#[from] SecretRefused),
    #[error("QuickJS sandbox error: {0}")]
    QuickJs(String),
    #[error("QuickJS execution timed out after {timeout_ms} ms")]
    Timeout { timeout_ms: u64 },
    #[error("QuickJS memory limit exceeded")]
    MemoryLimitExceeded,
    #[error("WASM sandbox error: {0}")]
    Wasm(String),
    #[error("WASM fuel cap exhausted (limit {limit})")]
    FuelExhausted { limit: u64 },
    #[error("plugin probe validation failed: {0}")]
    ProbeFailed(String),
    #[error("invalid stream URL: {0}")]
    InvalidUrl(String),
    #[error("invalid HTTP header: {0}")]
    InvalidHeader(String),
}
