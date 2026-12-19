use std::ffi::{c_int, c_ulong};
use std::ptr;

use tvos_protocol::PreviewFrame;

use crate::error::SceneError;
use crate::scene::{PREVIEW_HEIGHT, PREVIEW_WIDTH};

pub const DEFAULT_PREVIEW_JPEG_QUALITY: u8 = 72;

unsafe extern "C" {
    fn tvos_rgba_downsample_and_encode_jpeg(
        src_rgba: *const u8,
        src_w: c_int,
        src_h: c_int,
        dst_w: c_int,
        dst_h: c_int,
        flip_y: c_int,
        quality: c_int,
        out_jpeg: *mut *mut u8,
        out_size: *mut c_ulong,
    ) -> c_int;

    fn tvos_jpeg_free(buf: *mut u8);
}

/// Downsamples an RGBA8888 buffer (e.g. `1920x1080` UI FBO) in C and encodes a
/// `TJPF_RGBA` / `TJSAMP_420` JPEG via `libturbojpeg`.
pub fn encode_preview_jpeg(
    src_rgba: &[u8],
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
    flip_y: bool,
    quality: u8,
) -> Result<Vec<u8>, SceneError> {
    let expected = (src_w as usize)
        .checked_mul(src_h as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or(SceneError::JpegEncode(-1))?;
    if src_rgba.len() != expected || src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 {
        return Err(SceneError::JpegEncode(-1));
    }

    let mut out_ptr: *mut u8 = ptr::null_mut();
    let mut out_size: c_ulong = 0;

    let rc = unsafe {
        tvos_rgba_downsample_and_encode_jpeg(
            src_rgba.as_ptr(),
            src_w as c_int,
            src_h as c_int,
            dst_w as c_int,
            dst_h as c_int,
            c_int::from(flip_y),
            c_int::from(quality.clamp(1, 100)),
            &mut out_ptr,
            &mut out_size,
        )
    };

    if rc != 0 || out_ptr.is_null() || out_size == 0 {
        if !out_ptr.is_null() {
            unsafe { tvos_jpeg_free(out_ptr) };
        }
        return Err(SceneError::JpegEncode(rc));
    }

    let len = out_size as usize;
    let jpeg = unsafe { std::slice::from_raw_parts(out_ptr, len) }.to_vec();
    unsafe { tvos_jpeg_free(out_ptr) };
    Ok(jpeg)
}

/// Downsamples a UI framebuffer to `640x360`, compresses with `libturbojpeg` (quality 72),
/// and wraps into a `tvos_protocol::PreviewFrame` (`0x02` `UI_PREVIEW_JPEG`).
pub fn build_preview_frame_from_rgba(
    src_rgba: &[u8],
    src_w: u32,
    src_h: u32,
    flip_y: bool,
    drm_masked: bool,
    timestamp_ms: u32,
) -> Result<PreviewFrame, SceneError> {
    let jpeg = encode_preview_jpeg(
        src_rgba,
        src_w,
        src_h,
        PREVIEW_WIDTH,
        PREVIEW_HEIGHT,
        flip_y,
        DEFAULT_PREVIEW_JPEG_QUALITY,
    )?;
    Ok(PreviewFrame {
        drm_masked,
        timestamp_ms,
        jpeg,
    })
}
