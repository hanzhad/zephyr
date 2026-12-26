//! Image decoding port and deterministic stub implementation.

use std::fmt;

/// Decoded RGBA8 image buffer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub pixels_rgba8: Vec<u8>,
}

/// Errors produced by [`ImageDecoderPort::decode_rgba8`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImageDecodeError {
    EmptyInput,
    DimensionsOutOfBounds {
        width: u32,
        height: u32,
        max_width: u32,
        max_height: u32,
    },
    InvalidInput {
        reason: String,
    },
}

impl fmt::Display for ImageDecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyInput => write!(f, "image input bytes must not be empty"),
            Self::DimensionsOutOfBounds {
                width,
                height,
                max_width,
                max_height,
            } => write!(
                f,
                "image dimensions {width}x{height} are out of bounds (max {max_width}x{max_height})"
            ),
            Self::InvalidInput { reason } => write!(f, "invalid image input: {reason}"),
        }
    }
}

impl std::error::Error for ImageDecodeError {}

/// Port trait for decoding encoded image bytes into RGBA8 pixels.
pub trait ImageDecoderPort: Send + Sync {
    fn decode_rgba8(
        &self,
        bytes: &[u8],
        max_width: u32,
        max_height: u32,
    ) -> Result<DecodedImage, ImageDecodeError>;
}

/// Deterministic stub decoder that synthesizes RGBA8 pixels for valid inputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StubImageDecoder {
    width: u32,
    height: u32,
}

impl StubImageDecoder {
    /// Creates a stub decoder producing images of fixed `width` x `height`.
    pub fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }
}

impl ImageDecoderPort for StubImageDecoder {
    fn decode_rgba8(
        &self,
        bytes: &[u8],
        max_width: u32,
        max_height: u32,
    ) -> Result<DecodedImage, ImageDecodeError> {
        if bytes.is_empty() {
            return Err(ImageDecodeError::EmptyInput);
        }

        if self.width == 0
            || self.height == 0
            || max_width == 0
            || max_height == 0
            || self.width > max_width
            || self.height > max_height
        {
            return Err(ImageDecodeError::DimensionsOutOfBounds {
                width: self.width,
                height: self.height,
                max_width,
                max_height,
            });
        }

        let pixel_count = (self.width as usize)
            .checked_mul(self.height as usize)
            .ok_or_else(|| ImageDecodeError::InvalidInput {
                reason: "image pixel count overflows usize".to_string(),
            })?;
        let byte_len =
            pixel_count
                .checked_mul(4)
                .ok_or_else(|| ImageDecodeError::InvalidInput {
                    reason: "image buffer size overflows usize".to_string(),
                })?;

        let mut pixels_rgba8 = Vec::with_capacity(byte_len);
        for idx in 0..pixel_count {
            let seed = bytes[idx % bytes.len()];
            let idx_byte = (idx & 0xFF) as u8;
            pixels_rgba8.push(seed.wrapping_add(idx_byte));
            pixels_rgba8.push(seed.wrapping_mul(3).wrapping_add(idx_byte));
            pixels_rgba8.push(seed ^ idx_byte);
            pixels_rgba8.push(0xFF);
        }

        Ok(DecodedImage {
            width: self.width,
            height: self.height,
            pixels_rgba8,
        })
    }
}
