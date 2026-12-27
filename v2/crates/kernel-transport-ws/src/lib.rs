//! JSON frame encoding, decoding, protocol version checks, and size guards
//! for the Zephyr V2 WebSocket kernel transport (`KernelProtocol v1`).

mod server;

pub use server::{extract_raw_query_param, AssetHttpPort, CatalogHttpPort, HttpResponse, WsServer, WsServerConfig};

use contracts::kernel::{ClientCommand, CoreEvent, KernelProtocol, KERNEL_PROTOCOL_VERSION};
use serde::{de::DeserializeOwned, Deserialize, Serialize};

/// Maximum allowed size of a single UTF-8 JSON control frame in bytes.
pub const MAX_FRAME_BYTES: usize = 64 * 1024;

/// Errors returned when encoding, decoding, or validating a WebSocket frame.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FrameError {
    /// Input was not valid JSON or did not match the expected frame schema.
    #[error("malformed frame JSON")]
    MalformedJson,
    /// Serialized or received frame exceeded the configured byte limit.
    #[error("frame payload too large: {actual} bytes exceeds max {max} bytes")]
    PayloadTooLarge { actual: usize, max: usize },
    /// Frame protocol version did not match [`KERNEL_PROTOCOL_VERSION`].
    #[error("protocol version mismatch: expected {expected}, got {actual}")]
    VersionMismatch { expected: u32, actual: u32 },
}

/// Wire envelope wrapping every kernel command or event frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrameEnvelope<T> {
    /// Protocol version descriptor advertised by the sender.
    pub protocol: KernelProtocol,
    /// Typed command or event payload.
    pub payload: T,
}

/// Validates that `raw` does not exceed `max_bytes` UTF-8 bytes.
pub fn validate_frame_size(raw: &str, max_bytes: usize) -> Result<(), FrameError> {
    let actual = raw.len();
    if actual > max_bytes {
        return Err(FrameError::PayloadTooLarge {
            actual,
            max: max_bytes,
        });
    }
    Ok(())
}

/// Encodes a [`ClientCommand`] into a versioned JSON frame within [`MAX_FRAME_BYTES`].
pub fn encode_command_frame(cmd: &ClientCommand) -> Result<String, FrameError> {
    encode_frame(cmd)
}

/// Validates and decodes a [`ClientCommand`] from a raw JSON frame string.
pub fn decode_command_frame(raw: &str) -> Result<ClientCommand, FrameError> {
    decode_frame(raw)
}

/// Encodes a [`CoreEvent`] into a versioned JSON frame within [`MAX_FRAME_BYTES`].
pub fn encode_event_frame(event: &CoreEvent) -> Result<String, FrameError> {
    encode_frame(event)
}

/// Validates and decodes a [`CoreEvent`] from a raw JSON frame string.
pub fn decode_event_frame(raw: &str) -> Result<CoreEvent, FrameError> {
    decode_frame(raw)
}

fn encode_frame<T: Serialize>(payload: &T) -> Result<String, FrameError> {
    let envelope = FrameEnvelope {
        protocol: KernelProtocol::v1(),
        payload,
    };
    let raw = serde_json::to_string(&envelope).map_err(|_| FrameError::MalformedJson)?;
    validate_frame_size(&raw, MAX_FRAME_BYTES)?;
    Ok(raw)
}

fn decode_frame<T: DeserializeOwned>(raw: &str) -> Result<T, FrameError> {
    validate_frame_size(raw, MAX_FRAME_BYTES)?;
    let envelope: FrameEnvelope<serde_json::Value> =
        serde_json::from_str(raw).map_err(|_| FrameError::MalformedJson)?;
    if envelope.protocol.version != KERNEL_PROTOCOL_VERSION {
        return Err(FrameError::VersionMismatch {
            expected: KERNEL_PROTOCOL_VERSION,
            actual: envelope.protocol.version,
        });
    }
    serde_json::from_value(envelope.payload).map_err(|_| FrameError::MalformedJson)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_v2_frame_with_unknown_payload_shape_as_version_mismatch() {
        let raw = r#"{"protocol":{"version":2},"payload":{"NewV2Variant":{}}}"#;
        let expected = FrameError::VersionMismatch {
            expected: KERNEL_PROTOCOL_VERSION,
            actual: 2,
        };

        assert_eq!(decode_command_frame(raw), Err(expected.clone()));
        assert_eq!(decode_event_frame(raw), Err(expected));
    }
}
