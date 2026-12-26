//! CPU image decoder implementing [`ImageDecoderPort`] with magic-byte sniffing,
//! header-first decompression-bomb guards, and aspect-preserving variant resize.

use std::io::Cursor;

use contracts::common::AssetVariant;
use image::imageops::FilterType;
use image::{ImageFormat, ImageReader, Limits, RgbaImage};
use imgdec::{DecodedImage, ImageDecodeError, ImageDecoderPort};

const PNG_MAGIC: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];
const JPEG_MAGIC: [u8; 3] = [0xFF, 0xD8, 0xFF];

/// Default maximum single image dimension accepted before allocation.
pub const DEFAULT_MAX_DIMENSION: u32 = 2048;
/// Default maximum decoded RGBA8 buffer size accepted before allocation (16 MiB).
pub const DEFAULT_MAX_RGBA_BYTES: usize = 16 * 1024 * 1024;

/// Image format detected from leading magic bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageFormatKind {
    Png,
    Jpeg,
    Webp,
}

impl ImageFormatKind {
    fn to_image_format(self) -> ImageFormat {
        match self {
            Self::Png => ImageFormat::Png,
            Self::Jpeg => ImageFormat::Jpeg,
            Self::Webp => ImageFormat::WebP,
        }
    }
}

/// Inspects leading magic bytes to detect PNG, JPEG, or WebP.
pub fn sniff_format(bytes: &[u8]) -> Option<ImageFormatKind> {
    if bytes.len() >= PNG_MAGIC.len() && bytes[..8] == PNG_MAGIC {
        Some(ImageFormatKind::Png)
    } else if bytes.len() >= JPEG_MAGIC.len() && bytes[..3] == JPEG_MAGIC {
        Some(ImageFormatKind::Jpeg)
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some(ImageFormatKind::Webp)
    } else {
        None
    }
}

/// Returns the target bounding box `(max_width, max_height)` for a visual asset variant.
pub fn variant_bounds(variant: AssetVariant) -> (u32, u32) {
    match variant {
        AssetVariant::Thumb => (320, 180),
        AssetVariant::Poster => (360, 540),
        AssetVariant::Backdrop => (1280, 720),
        AssetVariant::Logo => (400, 160),
    }
}

/// Stateless CPU decoder implementing [`ImageDecoderPort`] for PNG, JPEG, and WebP.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CpuImageDecoder;

impl CpuImageDecoder {
    /// Creates a new stateless CPU image decoder.
    pub fn new() -> Self {
        Self
    }
}

impl ImageDecoderPort for CpuImageDecoder {
    fn decode_rgba8(
        &self,
        bytes: &[u8],
        max_width: u32,
        max_height: u32,
    ) -> Result<DecodedImage, ImageDecodeError> {
        if bytes.is_empty() {
            return Err(ImageDecodeError::EmptyInput);
        }
        let kind = sniff_format(bytes)
            .ok_or_else(|| invalid("unsupported or invalid image magic bytes"))?;
        let fmt = kind.to_image_format();

        let (width, height) = ImageReader::with_format(Cursor::new(bytes), fmt)
            .into_dimensions()
            .map_err(|e| invalid(format!("failed to read image header: {e}")))?;

        // Check caller bounds first, then the default 16 MiB RGBA8 bomb cap.
        if width == 0
            || height == 0
            || max_width == 0
            || max_height == 0
            || width > max_width
            || height > max_height
        {
            return Err(ImageDecodeError::DimensionsOutOfBounds {
                width,
                height,
                max_width,
                max_height,
            });
        }
        let rgba_bytes = (width as u64)
            .checked_mul(height as u64)
            .and_then(|px| px.checked_mul(4))
            .ok_or_else(|| invalid("RGBA8 buffer size overflows u64"))?;
        if rgba_bytes > DEFAULT_MAX_RGBA_BYTES as u64 {
            return Err(ImageDecodeError::DimensionsOutOfBounds {
                width,
                height,
                max_width: max_width.min(DEFAULT_MAX_DIMENSION),
                max_height: max_height.min(DEFAULT_MAX_DIMENSION),
            });
        }

        let mut limits = Limits::default();
        limits.max_image_width = Some(max_width);
        limits.max_image_height = Some(max_height);
        limits.max_alloc = Some(DEFAULT_MAX_RGBA_BYTES as u64);

        let mut reader = ImageReader::with_format(Cursor::new(bytes), fmt);
        reader.limits(limits);
        let decoded = reader
            .decode()
            .map_err(|e| invalid(format!("image decode failed: {e}")))?;
        let rgba = decoded.to_rgba8();
        Ok(DecodedImage {
            width: rgba.width(),
            height: rgba.height(),
            pixels_rgba8: rgba.into_raw(),
        })
    }
}

/// Resizes `image` to fit within `(max_width, max_height)` while preserving aspect ratio.
/// Images already within bounds are returned unchanged (never upscaled).
pub fn resize_to_fit(image: &DecodedImage, max_width: u32, max_height: u32) -> DecodedImage {
    if image.width == 0
        || image.height == 0
        || max_width == 0
        || max_height == 0
        || (image.width <= max_width && image.height <= max_height)
    {
        return image.clone();
    }
    let scale = (max_width as f64 / image.width as f64).min(max_height as f64 / image.height as f64);
    let target_w = ((image.width as f64 * scale).round() as u32).clamp(1, max_width);
    let target_h = ((image.height as f64 * scale).round() as u32).clamp(1, max_height);
    let Some(src) = RgbaImage::from_raw(image.width, image.height, image.pixels_rgba8.clone())
    else {
        return image.clone();
    };
    let dst = image::imageops::resize(&src, target_w, target_h, FilterType::Triangle);
    DecodedImage {
        width: dst.width(),
        height: dst.height(),
        pixels_rgba8: dst.into_raw(),
    }
}

/// Decodes `bytes` under the default 2048x2048 / 16 MiB guard and resizes it to fit `variant`.
pub fn decode_variant_rgba8(
    bytes: &[u8],
    variant: AssetVariant,
) -> Result<DecodedImage, ImageDecodeError> {
    let decoded = CpuImageDecoder::new().decode_rgba8(
        bytes,
        DEFAULT_MAX_DIMENSION,
        DEFAULT_MAX_DIMENSION,
    )?;
    let (max_w, max_h) = variant_bounds(variant);
    Ok(resize_to_fit(&decoded, max_w, max_h))
}

fn invalid(reason: impl Into<String>) -> ImageDecodeError {
    ImageDecodeError::InvalidInput {
        reason: reason.into(),
    }
}
