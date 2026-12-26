//! Acceptance tests for `imgdec` (Wave 1A).
//!
//! Expected zero-dependency public API in `imgdec`:
//!
//! - `#[derive(Clone, Debug, PartialEq, Eq)]`
//!   ```rust
//!   pub struct DecodedImage {
//!       pub width: u32,
//!       pub height: u32,
//!       pub pixels_rgba8: Vec<u8>,
//!   }
//!   ```
//!
//! - `#[derive(Clone, Debug, PartialEq, Eq)]` (implements `std::fmt::Display` + `std::error::Error`)
//!   ```rust
//!   pub enum ImageDecodeError {
//!       EmptyInput,
//!       DimensionsOutOfBounds {
//!           width: u32,
//!           height: u32,
//!           max_width: u32,
//!           max_height: u32,
//!       },
//!       InvalidInput {
//!           reason: String,
//!       },
//!   }
//!   ```
//!
//! - Object-safe `Send + Sync` port trait:
//!   ```rust
//!   pub trait ImageDecoderPort: Send + Sync {
//!       fn decode_rgba8(
//!           &self,
//!           bytes: &[u8],
//!           max_width: u32,
//!           max_height: u32,
//!       ) -> Result<DecodedImage, ImageDecodeError>;
//!   }
//!   ```
//!
//! - Deterministic stub decoder (implements `ImageDecoderPort`):
//!   ```rust
//!   #[derive(Clone, Copy, Debug, PartialEq, Eq)]
//!   pub struct StubImageDecoder { ... }
//!   impl StubImageDecoder {
//!       pub fn new(width: u32, height: u32) -> Self { ... }
//!   }
//!   ```
//!   - Rejects empty `bytes` with `Err(ImageDecodeError::EmptyInput)`.
//!   - Rejects `width == 0`, `height == 0`, `max_width == 0`, `max_height == 0`,
//!     `width > max_width`, or `height > max_height` with
//!     `Err(ImageDecodeError::DimensionsOutOfBounds { width, height, max_width, max_height })`.
//!   - On success, returns `DecodedImage` with `pixels_rgba8.len() == (width * height * 4) as usize`
//!     and deterministic pixel bytes for identical inputs.

use imgdec::{DecodedImage, ImageDecodeError, ImageDecoderPort, StubImageDecoder};

fn assert_port_bounds<T: ImageDecoderPort + Send + Sync>() {}

fn decode_via_dyn(
    decoder: &dyn ImageDecoderPort,
    bytes: &[u8],
    max_width: u32,
    max_height: u32,
) -> Result<DecodedImage, ImageDecodeError> {
    decoder.decode_rgba8(bytes, max_width, max_height)
}

#[test]
fn port_is_object_safe_send_and_sync() {
    assert_port_bounds::<StubImageDecoder>();
    let decoder = StubImageDecoder::new(2, 2);
    let img = decode_via_dyn(&decoder, b"fake-image-bytes", 4, 4).expect("decode should succeed");
    assert_eq!(img.width, 2);
    assert_eq!(img.height, 2);
    assert_eq!(img.pixels_rgba8.len(), 2 * 2 * 4);
}

#[test]
fn stub_decoder_rejects_empty_bytes() {
    let decoder = StubImageDecoder::new(4, 4);
    let err = decoder
        .decode_rgba8(&[], 16, 16)
        .expect_err("empty input must be rejected");
    assert_eq!(err, ImageDecodeError::EmptyInput);
    assert!(!err.to_string().is_empty());
}

#[test]
fn stub_decoder_enforces_max_width_and_height_bounds() {
    let wide = StubImageDecoder::new(9, 4);
    let err = wide
        .decode_rgba8(b"payload", 8, 8)
        .expect_err("width exceeding max_width must be rejected");
    assert_eq!(
        err,
        ImageDecodeError::DimensionsOutOfBounds {
            width: 9,
            height: 4,
            max_width: 8,
            max_height: 8,
        }
    );

    let tall = StubImageDecoder::new(4, 9);
    let err = tall
        .decode_rgba8(b"payload", 8, 8)
        .expect_err("height exceeding max_height must be rejected");
    assert_eq!(
        err,
        ImageDecodeError::DimensionsOutOfBounds {
            width: 4,
            height: 9,
            max_width: 8,
            max_height: 8,
        }
    );
}

#[test]
fn stub_decoder_rejects_zero_dimensions_and_zero_limits() {
    let zero_width = StubImageDecoder::new(0, 4);
    assert_eq!(
        zero_width.decode_rgba8(b"payload", 16, 16),
        Err(ImageDecodeError::DimensionsOutOfBounds {
            width: 0,
            height: 4,
            max_width: 16,
            max_height: 16,
        })
    );

    let zero_height = StubImageDecoder::new(4, 0);
    assert_eq!(
        zero_height.decode_rgba8(b"payload", 16, 16),
        Err(ImageDecodeError::DimensionsOutOfBounds {
            width: 4,
            height: 0,
            max_width: 16,
            max_height: 16,
        })
    );

    let decoder = StubImageDecoder::new(4, 4);
    assert_eq!(
        decoder.decode_rgba8(b"payload", 0, 16),
        Err(ImageDecodeError::DimensionsOutOfBounds {
            width: 4,
            height: 4,
            max_width: 0,
            max_height: 16,
        })
    );
    assert_eq!(
        decoder.decode_rgba8(b"payload", 16, 0),
        Err(ImageDecodeError::DimensionsOutOfBounds {
            width: 4,
            height: 4,
            max_width: 16,
            max_height: 0,
        })
    );
}

#[test]
fn stub_decoder_accepts_exact_boundary_dimensions() {
    let decoder = StubImageDecoder::new(8, 6);
    let img = decoder
        .decode_rgba8(b"png-stub", 8, 6)
        .expect("exact max dimensions must be accepted");
    assert_eq!(img.width, 8);
    assert_eq!(img.height, 6);
    assert_eq!(img.pixels_rgba8.len(), (8 * 6 * 4) as usize);
}

#[test]
fn stub_decoder_produces_deterministic_rgba8_output() {
    let decoder = StubImageDecoder::new(5, 3);
    let first = decoder
        .decode_rgba8(b"deterministic-input", 10, 10)
        .expect("first decode should succeed");
    let second = decoder
        .decode_rgba8(b"deterministic-input", 10, 10)
        .expect("second decode should succeed");

    assert_eq!(first, second);
    assert_eq!(first.width, 5);
    assert_eq!(first.height, 3);
    assert_eq!(first.pixels_rgba8.len(), (5 * 3 * 4) as usize);
}

#[test]
fn error_implements_std_error_and_display() {
    let errors: Vec<ImageDecodeError> = vec![
        ImageDecodeError::EmptyInput,
        ImageDecodeError::DimensionsOutOfBounds {
            width: 100,
            height: 50,
            max_width: 64,
            max_height: 64,
        },
        ImageDecodeError::InvalidInput {
            reason: "corrupt header".to_string(),
        },
    ];

    for err in errors {
        let dyn_err: &dyn std::error::Error = &err;
        assert!(!dyn_err.to_string().is_empty());
    }
}