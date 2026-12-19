use crate::types::{PreviewFrame, TouchDeltaFrame};

pub const OPCODE_TOUCH_DELTA: u8 = 0x01;
pub const OPCODE_UI_PREVIEW_JPEG: u8 = 0x02;

pub const TOUCH_DELTA_BYTE_LENGTH: usize = 6;
pub const PREVIEW_HEADER_BYTE_LENGTH: usize = 6;

pub const TOUCH_FLAG_TAP: u8 = 0x01;
pub const TOUCH_FLAG_PHASE_END: u8 = 0x02;
pub const TOUCH_FLAG_RIGHT_CLICK: u8 = 0x04;
pub const TOUCH_FLAG_SCROLL: u8 = 0x08;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtocolCodecErrorCode {
    InvalidLength,
    InvalidOpcode,
    InvalidPayload,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{code:?}: {message}")]
pub struct ProtocolCodecError {
    pub code: ProtocolCodecErrorCode,
    pub message: String,
}

impl ProtocolCodecError {
    fn new(code: ProtocolCodecErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

pub fn clamp_i16_from_f64(value: f64, field: &str) -> Result<i16, ProtocolCodecError> {
    if value.is_nan() {
        return Err(ProtocolCodecError::new(
            ProtocolCodecErrorCode::InvalidPayload,
            format!("Invalid {field} value: NaN"),
        ));
    }
    if value >= 32767.0 {
        return Ok(i16::MAX);
    }
    if value <= -32768.0 {
        return Ok(i16::MIN);
    }
    Ok(value.round() as i16)
}

pub fn encode_touch_delta(frame: &TouchDeltaFrame) -> [u8; TOUCH_DELTA_BYTE_LENGTH] {
    let mut flags: u8 = 0;
    if frame.tap {
        flags |= TOUCH_FLAG_TAP;
    }
    if frame.phase_end {
        flags |= TOUCH_FLAG_PHASE_END;
    }
    if frame.right_click {
        flags |= TOUCH_FLAG_RIGHT_CLICK;
    }
    if frame.scroll {
        flags |= TOUCH_FLAG_SCROLL;
    }

    let dx = frame.dx.to_le_bytes();
    let dy = frame.dy.to_le_bytes();
    [OPCODE_TOUCH_DELTA, flags, dx[0], dx[1], dy[0], dy[1]]
}

pub fn encode_touch_delta_clamped(
    tap: bool,
    phase_end: bool,
    right_click: bool,
    scroll: bool,
    dx: f64,
    dy: f64,
) -> Result<[u8; TOUCH_DELTA_BYTE_LENGTH], ProtocolCodecError> {
    let dx = clamp_i16_from_f64(dx, "dx")?;
    let dy = clamp_i16_from_f64(dy, "dy")?;
    Ok(encode_touch_delta(&TouchDeltaFrame {
        tap,
        phase_end,
        right_click,
        scroll,
        dx,
        dy,
    }))
}

pub fn decode_touch_delta(bytes: &[u8]) -> Result<TouchDeltaFrame, ProtocolCodecError> {
    if bytes.len() != TOUCH_DELTA_BYTE_LENGTH {
        return Err(ProtocolCodecError::new(
            ProtocolCodecErrorCode::InvalidLength,
            format!(
                "TOUCH_DELTA requires exactly {TOUCH_DELTA_BYTE_LENGTH} bytes, got {}",
                bytes.len()
            ),
        ));
    }
    if bytes[0] != OPCODE_TOUCH_DELTA {
        return Err(ProtocolCodecError::new(
            ProtocolCodecErrorCode::InvalidOpcode,
            format!("Expected TOUCH_DELTA opcode 0x01, got 0x{:02x}", bytes[0]),
        ));
    }

    let flags = bytes[1];
    Ok(TouchDeltaFrame {
        tap: (flags & TOUCH_FLAG_TAP) != 0,
        phase_end: (flags & TOUCH_FLAG_PHASE_END) != 0,
        right_click: (flags & TOUCH_FLAG_RIGHT_CLICK) != 0,
        scroll: (flags & TOUCH_FLAG_SCROLL) != 0,
        dx: i16::from_le_bytes([bytes[2], bytes[3]]),
        dy: i16::from_le_bytes([bytes[4], bytes[5]]),
    })
}

pub fn encode_preview_frame(frame: &PreviewFrame) -> Result<Vec<u8>, ProtocolCodecError> {
    if frame.jpeg.is_empty() {
        return Err(ProtocolCodecError::new(
            ProtocolCodecErrorCode::InvalidPayload,
            "UI_PREVIEW_JPEG requires non-empty jpeg payload",
        ));
    }

    let mut out = Vec::with_capacity(PREVIEW_HEADER_BYTE_LENGTH + frame.jpeg.len());
    out.push(OPCODE_UI_PREVIEW_JPEG);
    out.push(if frame.drm_masked { 1 } else { 0 });
    out.extend_from_slice(&frame.timestamp_ms.to_le_bytes());
    out.extend_from_slice(&frame.jpeg);
    Ok(out)
}

pub fn decode_preview_frame(bytes: &[u8]) -> Result<PreviewFrame, ProtocolCodecError> {
    if bytes.len() < PREVIEW_HEADER_BYTE_LENGTH + 1 {
        return Err(ProtocolCodecError::new(
            ProtocolCodecErrorCode::InvalidLength,
            format!(
                "UI_PREVIEW_JPEG requires at least {} bytes, got {}",
                PREVIEW_HEADER_BYTE_LENGTH + 1,
                bytes.len()
            ),
        ));
    }
    if bytes[0] != OPCODE_UI_PREVIEW_JPEG {
        return Err(ProtocolCodecError::new(
            ProtocolCodecErrorCode::InvalidOpcode,
            format!(
                "Expected UI_PREVIEW_JPEG opcode 0x02, got 0x{:02x}",
                bytes[0]
            ),
        ));
    }
    let drm_byte = bytes[1];
    if drm_byte > 1 {
        return Err(ProtocolCodecError::new(
            ProtocolCodecErrorCode::InvalidPayload,
            format!("Invalid drmMasked flag {drm_byte}; expected 0 or 1"),
        ));
    }

    let timestamp_ms = u32::from_le_bytes([bytes[2], bytes[3], bytes[4], bytes[5]]);
    let jpeg = bytes[PREVIEW_HEADER_BYTE_LENGTH..].to_vec();
    Ok(PreviewFrame {
        drm_masked: drm_byte == 1,
        timestamp_ms,
        jpeg,
    })
}
