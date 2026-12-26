//! Acceptance tests for Wave 1 slice R2 (`imgdec-cpu`).
//!
//! Verifies:
//! - Magic-byte sniffing and decoding of PNG, JPEG, and WebP images.
//! - Header-first decompression-bomb rejection (`> 2048x2048` / `> 16 MiB` RGBA8).
//! - Aspect-preserving resize for `Thumb`, `Poster`, `Backdrop`, and `Logo`.

use std::io::Cursor;

use contracts::common::AssetVariant;
use image::{ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};
use imgdec::{DecodedImage, ImageDecodeError, ImageDecoderPort};
use imgdec_cpu::{
    decode_variant_rgba8, resize_to_fit, sniff_format, variant_bounds, CpuImageDecoder,
    ImageFormatKind, DEFAULT_MAX_DIMENSION, DEFAULT_MAX_RGBA_BYTES,
};

const PNG_SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in bytes {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if (crc & 1) != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn push_chunk(out: &mut Vec<u8>, chunk_type: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let crc_start = out.len();
    out.extend_from_slice(chunk_type);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc32(&out[crc_start..]).to_be_bytes());
}

fn encode_bomb_header_png(width: u32, height: u32) -> Vec<u8> {
    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8; // bit depth
    ihdr[9] = 6; // RGBA

    let mut png = Vec::new();
    png.extend_from_slice(&PNG_SIGNATURE);
    push_chunk(&mut png, b"IHDR", &ihdr);
    push_chunk(
        &mut png,
        b"IDAT",
        &[0x78, 0x01, 0x01, 0x00, 0x00, 0xFF, 0xFF, 0x00, 0x00, 0x00, 0x01],
    );
    push_chunk(&mut png, b"IEND", &[]);
    png
}

fn encode_rgba_png(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
    let img = RgbaImage::from_pixel(width, height, Rgba(color));
    let mut out = Vec::new();
    img.write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
        .expect("encode PNG fixture");
    out
}

fn encode_rgb_jpeg(width: u32, height: u32, color: [u8; 3]) -> Vec<u8> {
    let img = RgbImage::from_pixel(width, height, Rgb(color));
    let mut out = Vec::new();
    img.write_to(&mut Cursor::new(&mut out), ImageFormat::Jpeg)
        .expect("encode JPEG fixture");
    out
}

fn encode_rgba_webp(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
    let img = RgbaImage::from_pixel(width, height, Rgba(color));
    let mut out = Vec::new();
    img.write_to(&mut Cursor::new(&mut out), ImageFormat::WebP)
        .expect("encode WebP fixture");
    out
}

#[test]
fn magic_byte_sniff_identifies_png_jpeg_webp_and_rejects_unknown() {
    let png = encode_rgba_png(2, 2, [10, 20, 30, 255]);
    let jpeg = encode_rgb_jpeg(2, 2, [200, 100, 50]);
    let webp = encode_rgba_webp(2, 2, [15, 25, 35, 255]);

    assert_eq!(sniff_format(&png), Some(ImageFormatKind::Png));
    assert_eq!(sniff_format(&jpeg), Some(ImageFormatKind::Jpeg));
    assert_eq!(sniff_format(&webp), Some(ImageFormatKind::Webp));
    assert_eq!(sniff_format(b""), None);
    assert_eq!(sniff_format(b"GIF89a......"), None);
    assert_eq!(sniff_format(b"not-an-image"), None);
}

#[test]
fn decodes_png_jpeg_and_webp_to_rgba8() {
    let decoder = CpuImageDecoder::new();

    let png = encode_rgba_png(4, 3, [12, 34, 56, 200]);
    let png_out = decoder
        .decode_rgba8(&png, 64, 64)
        .expect("PNG must decode");
    assert_eq!(png_out.width, 4);
    assert_eq!(png_out.height, 3);
    assert_eq!(png_out.pixels_rgba8.len(), 4 * 3 * 4);
    assert_eq!(&png_out.pixels_rgba8[0..4], &[12, 34, 56, 200]);

    let jpeg = encode_rgb_jpeg(8, 6, [200, 40, 20]);
    let jpeg_out = decoder
        .decode_rgba8(&jpeg, 64, 64)
        .expect("JPEG must decode");
    assert_eq!(jpeg_out.width, 8);
    assert_eq!(jpeg_out.height, 6);
    assert_eq!(jpeg_out.pixels_rgba8.len(), 8 * 6 * 4);
    assert_eq!(jpeg_out.pixels_rgba8[3], 255);
    assert!(jpeg_out.pixels_rgba8[0] > 180);

    let webp = encode_rgba_webp(5, 4, [30, 120, 210, 255]);
    let webp_out = decoder
        .decode_rgba8(&webp, 64, 64)
        .expect("WebP must decode");
    assert_eq!(webp_out.width, 5);
    assert_eq!(webp_out.height, 4);
    assert_eq!(webp_out.pixels_rgba8.len(), 5 * 4 * 4);
    assert_eq!(&webp_out.pixels_rgba8[0..4], &[30, 120, 210, 255]);
}

#[test]
fn rejects_decompression_bomb_above_2048_or_16mib_before_allocation() {
    let decoder = CpuImageDecoder::new();
    assert_eq!(DEFAULT_MAX_DIMENSION, 2048);
    assert_eq!(DEFAULT_MAX_RGBA_BYTES, 16 * 1024 * 1024);

    // Dimensions exceed 2048x2048 even when caller passes higher limits.
    let over_dim = encode_bomb_header_png(2049, 2049);
    let err = decoder
        .decode_rgba8(&over_dim, 4096, 4096)
        .expect_err("2049x2049 (> 16 MiB RGBA8) must be rejected before allocation");
    assert!(
        matches!(err, ImageDecodeError::DimensionsOutOfBounds { .. }),
        "expected DimensionsOutOfBounds, got {err:?}"
    );

    // Wide strip exceeding 16 MiB RGBA8 (e.g. 5000 x 1000 * 4 = 20 MiB).
    let over_bytes = encode_bomb_header_png(5000, 1000);
    let err2 = decoder
        .decode_rgba8(&over_bytes, 8192, 8192)
        .expect_err("5000x1000 (> 16 MiB RGBA8) must be rejected before allocation");
    assert!(
        matches!(err2, ImageDecodeError::DimensionsOutOfBounds { .. }),
        "expected DimensionsOutOfBounds, got {err2:?}"
    );

    // Variant decode also enforces the default 2048x2048 / 16 MiB guard.
    let err3 = decode_variant_rgba8(&over_dim, AssetVariant::Poster)
        .expect_err("decode_variant_rgba8 must reject oversized headers");
    assert!(
        matches!(err3, ImageDecodeError::DimensionsOutOfBounds { .. }),
        "expected DimensionsOutOfBounds, got {err3:?}"
    );
}

#[test]
fn resize_to_fit_preserves_aspect_ratio_and_variant_bounds() {
    // Verify distinct bounded boxes for all variants.
    for variant in [
        AssetVariant::Thumb,
        AssetVariant::Poster,
        AssetVariant::Backdrop,
        AssetVariant::Logo,
    ] {
        let (bw, bh) = variant_bounds(variant);
        assert!(bw > 0 && bw <= DEFAULT_MAX_DIMENSION);
        assert!(bh > 0 && bh <= DEFAULT_MAX_DIMENSION);
    }

    // Small image must NOT be upscaled.
    let tiny = DecodedImage {
        width: 40,
        height: 20,
        pixels_rgba8: vec![0xFF; 40 * 20 * 4],
    };
    let same = resize_to_fit(&tiny, 320, 180);
    assert_eq!(same.width, 40);
    assert_eq!(same.height, 20);
    assert_eq!(same.pixels_rgba8.len(), 40 * 20 * 4);

    // Wide 1600x800 (2:1) image resized for Thumb (320x180) must fit inside and keep 2:1.
    let thumb_png = encode_rgba_png(1600, 800, [80, 120, 160, 255]);
    let thumb = decode_variant_rgba8(&thumb_png, AssetVariant::Thumb).expect("thumb resize");
    let (tw, th) = variant_bounds(AssetVariant::Thumb);
    assert!(thumb.width <= tw && thumb.height <= th);
    assert_eq!(thumb.width, tw);
    assert_eq!(thumb.height, tw / 2);

    // Tall 600x1200 (1:2) image resized for Poster (360x540) must fit inside and keep 1:2.
    let poster_png = encode_rgba_png(600, 1200, [40, 200, 90, 255]);
    let poster = decode_variant_rgba8(&poster_png, AssetVariant::Poster).expect("poster resize");
    let (pw, ph) = variant_bounds(AssetVariant::Poster);
    assert!(poster.width <= pw && poster.height <= ph);
    assert_eq!(poster.height, ph);
    assert_eq!(poster.width, ph / 2);

    // Backdrop and Logo decode & fit within their bounds.
    let backdrop_png = encode_rgba_png(1920, 1080, [20, 30, 40, 255]);
    let backdrop =
        decode_variant_rgba8(&backdrop_png, AssetVariant::Backdrop).expect("backdrop resize");
    let (bw, bh) = variant_bounds(AssetVariant::Backdrop);
    assert!(backdrop.width <= bw && backdrop.height <= bh);

    let logo_png = encode_rgba_png(800, 200, [255, 255, 255, 255]);
    let logo = decode_variant_rgba8(&logo_png, AssetVariant::Logo).expect("logo resize");
    let (lw, lh) = variant_bounds(AssetVariant::Logo);
    assert!(logo.width <= lw && logo.height <= lh);
}
