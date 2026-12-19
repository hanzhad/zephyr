use thiserror::Error;
use tvos_protocol::SecretRefused;

#[derive(Debug, Error)]
pub enum ServiceError {
    #[error("authentication required or rejected: {0}")]
    Auth(String),
    #[error("network error: {0}")]
    Network(String),
    #[error("upstream service error: {0}")]
    Service(String),
    #[error("invalid response format: {0}")]
    Format(String),
    #[error("invalid argument: {0}")]
    InvalidArgument(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error(transparent)]
    SecretRefused(#[from] SecretRefused),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}
