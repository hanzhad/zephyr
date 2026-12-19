use thiserror::Error;
use tvos_protocol::{ArbitratorError, CastBridgeError};

#[derive(Debug, Error)]
pub enum ServiceError {
    #[error("invalid argument: {0}")]
    InvalidArgument(String),
    #[error(transparent)]
    Arbitrator(#[from] ArbitratorError),
    #[error(transparent)]
    CastBridge(#[from] CastBridgeError),
    #[error("miracast receiver error: {0}")]
    Miracast(String),
}
