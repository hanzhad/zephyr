use std::ffi::c_void;
use std::os::raw::c_int;
use std::slice;

use crate::error::StoreError;

unsafe extern "C" {
    fn WebPGetDecoderVersion() -> c_int;
    fn WebPGetInfo(
        data: *const u8,
        data_size: usize,
        width: *mut c_int,
        height: *mut c_int,
    ) -> c_int;
    fn WebPEncodeRGBA(
        rgba: *const u8,
        width: c_int,
        height: c_int,
        stride: c_int,
        quality_factor: f32,
        output: *mut *mut u8,
    ) -> usize;
    fn WebPDecodeRGBA(
        data: *const u8,
        data_size: usize,
        width: *mut c_int,
        height: *mut c_int,
    ) -> *mut u8;
    fn WebPFree(ptr: *mut c_void);
}

struct WebpPtr(*mut u8);

impl Drop for WebpPtr {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: pointer was allocated by libwebp (`WebPEncodeRGBA` / `WebPDecodeRGBA`).
            unsafe { WebPFree(self.0.cast::<c_void>()) };
            self.0 = std::ptr::null_mut();
        }
    }
}

/// Returns the linked `libwebp` decoder ABI version (e.g., `0x010302` for 1.3.2).
pub fn libwebp_version() -> i32 {
    // SAFETY: pure version query with no pointers.
    unsafe { WebPGetDecoderVersion() }
}

/// Inspect WebP header dimensions without decoding pixels.
pub fn webp_info(data: &[u8]) -> Option<(u32, u32)> {
    if data.len() < 12 || &data[0..4] != b"RIFF" || &data[8..12] != b"WEBP" {
        return None;
    }
    let mut w: c_int = 0;
    let mut h: c_int = 0;
    // SAFETY: `data` is a valid slice and `w`/`h` are valid stack pointers.
    let ok = unsafe { WebPGetInfo(data.as_ptr(), data.len(), &mut w, &mut h) };
    if ok != 0 && w > 0 && h > 0 {
        Some((w as u32, h as u32))
    } else {
        None
    }
}

/// Encode tightly packed RGBA8888 pixels into WebP using `libwebp`'s `WebPEncodeRGBA`.
pub fn encode_rgba_to_webp(
    rgba: &[u8],
    width: u32,
    height: u32,
    quality: f32,
) -> Result<Vec<u8>, StoreError> {
    if width == 0 || height == 0 {
        return Err(StoreError::Webp(
            "image dimensions must be non-zero".to_owned(),
        ));
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| StoreError::Webp("image dimensions overflow".to_owned()))?;
    if rgba.len() != expected {
        return Err(StoreError::Webp(format!(
            "RGBA buffer length {} does not match {}x{}x4 ({})",
            rgba.len(),
            width,
            height,
            expected
        )));
    }
    let w_i32 = c_int::try_from(width)
        .map_err(|_| StoreError::Webp("image width exceeds c_int".to_owned()))?;
    let h_i32 = c_int::try_from(height)
        .map_err(|_| StoreError::Webp("image height exceeds c_int".to_owned()))?;
    let stride = w_i32
        .checked_mul(4)
        .ok_or_else(|| StoreError::Webp("image stride overflow".to_owned()))?;

    let mut out_ptr: *mut u8 = std::ptr::null_mut();
    let q = if quality.is_finite() {
        quality.clamp(0.0, 100.0)
    } else {
        80.0
    };

    // SAFETY: `rgba` has exact `height * stride` bytes, and `out_ptr` receives a libwebp buffer freed via `WebpPtr`.
    let out_len = unsafe { WebPEncodeRGBA(rgba.as_ptr(), w_i32, h_i32, stride, q, &mut out_ptr) };
    let _guard = WebpPtr(out_ptr);
    if out_len == 0 || out_ptr.is_null() {
        return Err(StoreError::Webp("WebPEncodeRGBA failed".to_owned()));
    }

    // SAFETY: `WebPEncodeRGBA` succeeded and returned `out_len` valid bytes at `out_ptr`.
    let encoded = unsafe { slice::from_raw_parts(out_ptr, out_len) }.to_vec();
    Ok(encoded)
}

/// Decode a WebP bitstream into RGBA8888 `(width, height, rgba_bytes)` via `WebPDecodeRGBA`.
pub fn decode_webp_to_rgba(webp: &[u8]) -> Result<(u32, u32, Vec<u8>), StoreError> {
    if webp.is_empty() {
        return Err(StoreError::Webp("empty WebP payload".to_owned()));
    }
    let mut w: c_int = 0;
    let mut h: c_int = 0;
    // SAFETY: `webp` is valid for `webp.len()` bytes; output buffer is freed via `WebpPtr`.
    let ptr = unsafe { WebPDecodeRGBA(webp.as_ptr(), webp.len(), &mut w, &mut h) };
    let _guard = WebpPtr(ptr);
    if ptr.is_null() || w <= 0 || h <= 0 {
        return Err(StoreError::Webp("WebPDecodeRGBA failed".to_owned()));
    }
    let width = w as u32;
    let height = h as u32;
    let byte_len = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| StoreError::Webp("decoded RGBA dimensions overflow".to_owned()))?;
    // SAFETY: `WebPDecodeRGBA` allocates `width * height * 4` RGBA bytes.
    let rgba = unsafe { slice::from_raw_parts(ptr, byte_len) }.to_vec();
    Ok((width, height, rgba))
}

/// Accept WebP directly (validating its header) or decode PNG/JPEG via `image` and encode to WebP.
pub fn normalize_to_webp(bytes: &[u8], quality: f32) -> Result<Vec<u8>, StoreError> {
    if bytes.is_empty() {
        return Err(StoreError::Webp("empty image input".to_owned()));
    }
    if webp_info(bytes).is_some() {
        return Ok(bytes.to_vec());
    }
    let decoded = image::load_from_memory(bytes)?.into_rgba8();
    encode_rgba_to_webp(decoded.as_raw(), decoded.width(), decoded.height(), quality)
}
