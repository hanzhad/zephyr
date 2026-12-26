//! Acceptance tests for `imgdec-cpu` (Wave 1B).
//!
//! Expected public API in `imgdec_cpu`:
//!
//! - `imgdec-cpu` depends on `imgdec` (`imgdec = { path = "../imgdec" }`).
//! - Stateless CPU decoder implementing `imgdec::ImageDecoderPort`:
//!   ```rust
//!   #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
//!   pub struct CpuImageDecoder;
//!
//!   impl CpuImageDecoder {
//!       pub fn new() -> Self { Self }
//!   }
//!
//!   impl ImageDecoderPort for CpuImageDecoder { ... }
//!   ```
//!
//! Behavior:
//! - Rejects empty input bytes with `Err(ImageDecodeError::EmptyInput)`.
//! - Decodes valid PNG RGBA8 image bytes into `DecodedImage` with exact
//!   `width`, `height`, and `pixels_rgba8`.
//! - Rejects invalid/corrupt or truncated bytes with
//!   `Err(ImageDecodeError::InvalidInput { reason })`.
//! - Checks header dimensions BEFORE allocating/decoding full pixel buffers:
//!   rejects `width == 0`, `height == 0`, `max_width == 0`, `max_height == 0`,
//!   `width > max_width`, or `height > max_height` with
//!   `Err(ImageDecodeError::DimensionsOutOfBounds { width, height, max_width, max_height })`.
//! - Accepts images whose dimensions exactly equal `(max_width, max_height)`.

use imgdec::{DecodedImage, ImageDecodeError, ImageDecoderPort};
use imgdec_cpu::CpuImageDecoder;

const PNG_SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in bytes {
        crc ^= b as u32;
        for _ in 0..8 {
            if (crc & 1) != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

fn adler32(bytes: &[u8]) -> u32 {
    const MOD: u32 = 65_521;
    let mut s1: u32 = 1;
    let mut s2: u32 = 0;
    for &b in bytes {
        s1 = (s1 + b as u32) % MOD;
        s2 = (s2 + s1) % MOD;
    }
    (s2 << 16) | s1
}

fn push_chunk(out: &mut Vec<u8>, chunk_type: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let crc_start = out.len();
    out.extend_from_slice(chunk_type);
    out.extend_from_slice(data);
    let crc = crc32(&out[crc_start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn encode_ihdr(width: u32, height: u32) -> [u8; 13] {
    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8; // bit depth: 8
    ihdr[9] = 6; // color type: RGBA
    ihdr[10] = 0; // compression: deflate
    ihdr[11] = 0; // filter: adaptive (0)
    ihdr[12] = 0; // interlace: none
    ihdr
}

/// Builds a spec-compliant uncompressed (stored DEFLATE) 8-bit RGBA PNG.
fn encode_png_rgba8(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let row_bytes = (width as usize) * 4;
    assert_eq!(rgba.len(), row_bytes * (height as usize));

    let mut raw = Vec::with_capacity((row_bytes + 1) * (height as usize));
    for y in 0..height as usize {
        raw.push(0); // filter type: None
        let start = y * row_bytes;
        raw.extend_from_slice(&rgba[start..start + row_bytes]);
    }

    let mut zlib = Vec::with_capacity(raw.len() + 16);
    zlib.extend_from_slice(&[0x78, 0x01]); // valid zlib header (CM=8, CINFO=7, FCHECK=1)

    if raw.is_empty() {
        zlib.push(0x01); // BFINAL=1, BTYPE=00 (stored)
        zlib.extend_from_slice(&0u16.to_le_bytes());
        zlib.extend_from_slice(&(!0u16).to_le_bytes());
    } else {
        let mut offset = 0;
        while offset < raw.len() {
            let chunk_len = (raw.len() - offset).min(65_535);
            let is_last = offset + chunk_len == raw.len();
            zlib.push(if is_last { 0x01 } else { 0x00 });
            let len_u16 = chunk_len as u16;
            zlib.extend_from_slice(&len_u16.to_le_bytes());
            zlib.extend_from_slice(&(!len_u16).to_le_bytes());
            zlib.extend_from_slice(&raw[offset..offset + chunk_len]);
            offset += chunk_len;
        }
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut png = Vec::new();
    png.extend_from_slice(&PNG_SIGNATURE);
    push_chunk(&mut png, b"IHDR", &encode_ihdr(width, height));
    push_chunk(&mut png, b"IDAT", &zlib);
    push_chunk(&mut png, b"IEND", &[]);
    png
}

/// Builds a PNG with a forged huge IHDR dimension header (decompression-bomb style)
/// and minimal IDAT/IEND chunks so dimension guards can be tested without huge memory.
fn encode_bomb_header_png(width: u32, height: u32) -> Vec<u8> {
    let mut png = Vec::new();
    png.extend_from_slice(&PNG_SIGNATURE);
    push_chunk(&mut png, b"IHDR", &encode_ihdr(width, height));
    push_chunk(&mut png, b"IDAT", &[0x78, 0x01, 0x01, 0x00, 0x00, 0xFF, 0xFF, 0x00, 0x00, 0x00, 0x01]);
    push_chunk(&mut png, b"IEND", &[]);
    png
}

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
fn cpu_decoder_implements_object_safe_port_and_default() {
    assert_port_bounds::<CpuImageDecoder>();
    let decoder = CpuImageDecoder::default();
    assert_eq!(decoder, CpuImageDecoder::new());

    let pixel = [0x11, 0x22, 0x33, 0xFF];
    let png = encode_png_rgba8(1, 1, &pixel);
    let img = decode_via_dyn(&decoder, &png, 16, 16).expect("1x1 PNG must decode");
    assert_eq!(img.width, 1);
    assert_eq!(img.height, 1);
    assert_eq!(img.pixels_rgba8, pixel);
}

#[test]
fn cpu_decoder_decodes_valid_2x2_rgba8_png() {
    let decoder = CpuImageDecoder::new();
    let pixels = vec![
        255, 0, 0, 255, // red
        0, 255, 0, 255, // green
        0, 0, 255, 255, // blue
        128, 64, 32, 200, // semi-transparent
    ];
    let png = encode_png_rgba8(2, 2, &pixels);

    let decoded = decoder
        .decode_rgba8(&png, 64, 64)
        .expect("valid 2x2 RGBA8 PNG must decode");

    assert_eq!(
        decoded,
        DecodedImage {
            width: 2,
            height: 2,
            pixels_rgba8: pixels,
        }
    );
}

#[test]
fn cpu_decoder_accepts_exact_boundary_dimensions() {
    let decoder = CpuImageDecoder::new();
    let pixels = vec![0xAAu8; 3 * 2 * 4];
    let png = encode_png_rgba8(3, 2, &pixels);

    let decoded = decoder
        .decode_rgba8(&png, 3, 2)
        .expect("dimensions equal to max bounds must succeed");
    assert_eq!(decoded.width, 3);
    assert_eq!(decoded.height, 2);
    assert_eq!(decoded.pixels_rgba8, pixels);
}

#[test]
fn cpu_decoder_rejects_empty_input() {
    let decoder = CpuImageDecoder::new();
    let err = decoder
        .decode_rgba8(&[], 64, 64)
        .expect_err("empty bytes must be rejected");
    assert_eq!(err, ImageDecodeError::EmptyInput);
    assert!(!err.to_string().is_empty());
}

#[test]
fn cpu_decoder_rejects_invalid_and_truncated_bytes() {
    let decoder = CpuImageDecoder::new();

    let garbage_err = decoder
        .decode_rgba8(b"not-a-valid-image", 64, 64)
        .expect_err("invalid header must be rejected");
    assert!(
        matches!(garbage_err, ImageDecodeError::InvalidInput { .. }),
        "expected InvalidInput for garbage bytes, got {garbage_err:?}"
    );
    assert!(!garbage_err.to_string().is_empty());

    let valid_png = encode_png_rgba8(2, 2, &[0x42u8; 2 * 2 * 4]);
    let truncated_header = &valid_png[..12];
    let hdr_err = decoder
        .decode_rgba8(truncated_header, 64, 64)
        .expect_err("truncated header must be rejected");
    assert!(
        matches!(hdr_err, ImageDecodeError::InvalidInput { .. }),
        "expected InvalidInput for truncated header, got {hdr_err:?}"
    );

    let truncated_body = &valid_png[..valid_png.len() - 10];
    let body_err = decoder
        .decode_rgba8(truncated_body, 64, 64)
        .expect_err("truncated PNG body must be rejected");
    assert!(
        matches!(body_err, ImageDecodeError::InvalidInput { .. }),
        "expected InvalidInput for truncated body, got {body_err:?}"
    );
}

#[test]
fn cpu_decoder_enforces_max_width_and_max_height_limits() {
    let decoder = CpuImageDecoder::new();

    let wide = encode_png_rgba8(5, 2, &[0x10u8; 5 * 2 * 4]);
    let wide_err = decoder
        .decode_rgba8(&wide, 4, 4)
        .expect_err("width > max_width must be rejected");
    assert_eq!(
        wide_err,
        ImageDecodeError::DimensionsOutOfBounds {
            width: 5,
            height: 2,
            max_width: 4,
            max_height: 4,
        }
    );

    let tall = encode_png_rgba8(2, 5, &[0x20u8; 2 * 5 * 4]);
    let tall_err = decoder
        .decode_rgba8(&tall, 4, 4)
        .expect_err("height > max_height must be rejected");
    assert_eq!(
        tall_err,
        ImageDecodeError::DimensionsOutOfBounds {
            width: 2,
            height: 5,
            max_width: 4,
            max_height: 4,
        }
    );
}

#[test]
fn cpu_decoder_guards_against_decompression_bomb_dimensions() {
    let decoder = CpuImageDecoder::new();
    let bomb = encode_bomb_header_png(100_000, 100_000);

    let err = decoder
        .decode_rgba8(&bomb, 4096, 4096)
        .expect_err("oversized header dimensions must be rejected before allocation");
    assert_eq!(
        err,
        ImageDecodeError::DimensionsOutOfBounds {
            width: 100_000,
            height: 100_000,
            max_width: 4096,
            max_height: 4096,
        }
    );
}

#[test]
fn cpu_decoder_rejects_zero_dimension_limits() {
    let decoder = CpuImageDecoder::new();
    let png = encode_png_rgba8(2, 2, &[0xFFu8; 2 * 2 * 4]);

    assert_eq!(
        decoder.decode_rgba8(&png, 0, 16),
        Err(ImageDecodeError::DimensionsOutOfBounds {
            width: 2,
            height: 2,
            max_width: 0,
            max_height: 16,
        })
    );
    assert_eq!(
        decoder.decode_rgba8(&png, 16, 0),
        Err(ImageDecodeError::DimensionsOutOfBounds {
            width: 2,
            height: 2,
            max_width: 16,
            max_height: 0,
        })
    );
}