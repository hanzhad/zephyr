//! Contract test harness verifying Screen <-> OS <-> Assets port invariants.

use bytes::Bytes;
use contracts::common::{AssetId, AssetVariant, RectU32};
use contracts::data::{AssetLookupPort, AssetWritePort};
use contracts::display::{
    DisplaySurfacePort, DrawOp, SurfaceError, TextureFormat, TextureKey, UiFrame,
};

const RGBA8_PIXEL: &[u8] = &[255, 255, 255, 255];
const ALPHA8_PIXEL: &[u8] = &[255];

fn upload_texture_for_key(
    surface: &dyn DisplaySurfacePort,
    epoch: u64,
    key: TextureKey,
) -> Result<(), String> {
    let (format, bytes) = match &key {
        TextureKey::Asset { .. } => (TextureFormat::Rgba8, Bytes::from_static(RGBA8_PIXEL)),
        TextureKey::GlyphAtlas(_) => (TextureFormat::Alpha8, Bytes::from_static(ALPHA8_PIXEL)),
    };
    surface
        .upload_texture(epoch, key, 1, 1, format, bytes)
        .map_err(|err| format!("upload_texture failed at epoch {epoch}: {err:?}"))
}

fn minimal_frame(frame_id: u64, surface_epoch: u64, viewport: RectU32) -> UiFrame {
    UiFrame {
        frame_id,
        surface_epoch,
        viewport,
        dirty_rects: Vec::new(),
        ops: Vec::new(),
    }
}

/// Verifies a `UiFrame` against `surface`:
/// - `frame.viewport.width > 0 && frame.viewport.height > 0`
/// - `frame.surface_epoch == surface.viewport().surface_epoch`
/// - `DrawOp::PushClip` / `DrawOp::PopClip` nesting is balanced
/// - For every `DrawOp::TexturedQuad { key, .. }`, uploads non-empty `Bytes` via `&self`
///   using `TextureFormat::Rgba8` for `TextureKey::Asset { .. }` and
///   `TextureFormat::Alpha8` for `TextureKey::GlyphAtlas(_)` at `frame.surface_epoch`
/// - Submits `frame.clone()` via `surface.submit_ui_frame(...)` and propagates errors
pub fn verify_uiframe_contract(
    surface: &dyn DisplaySurfacePort,
    frame: &UiFrame,
) -> Result<(), String> {
    if frame.viewport.width == 0 || frame.viewport.height == 0 {
        return Err(format!(
            "frame viewport must be non-empty, got {}x{}",
            frame.viewport.width, frame.viewport.height
        ));
    }

    let current_epoch = surface.viewport().surface_epoch;
    if frame.surface_epoch != current_epoch {
        return Err(format!(
            "frame surface_epoch {} does not match surface viewport epoch {}",
            frame.surface_epoch, current_epoch
        ));
    }

    let mut clip_depth: usize = 0;
    for op in &frame.ops {
        match op {
            DrawOp::PushClip { .. } => {
                clip_depth += 1;
            }
            DrawOp::PopClip => {
                if clip_depth == 0 {
                    return Err("unbalanced DrawOp::PopClip with empty clip stack".to_string());
                }
                clip_depth -= 1;
            }
            DrawOp::Rect { .. }
            | DrawOp::LinearGradient { .. }
            | DrawOp::ShadowQuad { .. }
            | DrawOp::TexturedQuad { .. } => {}
        }
    }
    if clip_depth != 0 {
        return Err(format!(
            "unbalanced clip stack: {clip_depth} unclosed DrawOp::PushClip op(s)"
        ));
    }

    for op in &frame.ops {
        if let DrawOp::TexturedQuad { key, .. } = op {
            upload_texture_for_key(surface, frame.surface_epoch, key.clone())?;
        }
    }

    surface
        .submit_ui_frame(frame.clone())
        .map_err(|err| format!("submit_ui_frame failed at epoch {}: {err:?}", frame.surface_epoch))
}

/// Verifies recovery after `SurfaceError::ContextReset { new_epoch }`:
/// - Submits a minimal valid `UiFrame` with `stale_epoch`
/// - Requires `Err(SurfaceError::ContextReset { new_epoch })` with `new_epoch > stale_epoch`
/// - Confirms `surface.viewport().surface_epoch == new_epoch`
/// - Re-uploads both `TextureKey::Asset` (`TextureFormat::Rgba8`) and
///   `TextureKey::GlyphAtlas` (`TextureFormat::Alpha8`) as `Bytes` at `new_epoch`
/// - Re-submits a valid `UiFrame` at `new_epoch` and returns `Ok(new_epoch)`
pub fn verify_context_reset_recovery(
    surface: &dyn DisplaySurfacePort,
    stale_epoch: u64,
) -> Result<u64, String> {
    let vp = surface.viewport();
    let viewport = RectU32 {
        x: 0,
        y: 0,
        width: vp.width.max(1),
        height: vp.height.max(1),
    };

    let stale_frame = minimal_frame(0, stale_epoch, viewport);
    let new_epoch = match surface.submit_ui_frame(stale_frame) {
        Err(SurfaceError::ContextReset { new_epoch }) => new_epoch,
        Err(other) => {
            return Err(format!(
                "expected SurfaceError::ContextReset for stale_epoch {stale_epoch}, got {other:?}"
            ));
        }
        Ok(()) => {
            return Err(format!(
                "expected SurfaceError::ContextReset for stale_epoch {stale_epoch}, got Ok(())"
            ));
        }
    };

    if new_epoch <= stale_epoch {
        return Err(format!(
            "ContextReset new_epoch ({new_epoch}) must be greater than stale_epoch ({stale_epoch})"
        ));
    }

    let current_epoch = surface.viewport().surface_epoch;
    if current_epoch != new_epoch {
        return Err(format!(
            "surface viewport epoch ({current_epoch}) does not match ContextReset new_epoch ({new_epoch})"
        ));
    }

    let asset_key = TextureKey::Asset {
        id: AssetId("context-reset-recovery".to_string()),
        variant: AssetVariant::Thumb,
    };
    upload_texture_for_key(surface, new_epoch, asset_key)?;
    upload_texture_for_key(surface, new_epoch, TextureKey::GlyphAtlas(0))?;

    let recovered_frame = minimal_frame(1, new_epoch, viewport);
    surface
        .submit_ui_frame(recovered_frame)
        .map_err(|err| format!("recovery submit_ui_frame failed at epoch {new_epoch}: {err:?}"))?;

    Ok(new_epoch)
}

/// Verifies `AssetWritePort` -> `AssetLookupPort` roundtrip invariants:
/// - Calls `writer.store_asset(id, variant, payload.clone())`
/// - Calls `lookup.lookup_asset(id, variant)` and requires `Ok(Some(fetched))` with `fetched == payload`
/// - Calls `lookup.lookup_asset` with a distinct missing `AssetId` and requires `Ok(None)`
pub fn verify_asset_roundtrip(
    lookup: &dyn AssetLookupPort,
    writer: &dyn AssetWritePort,
    id: &AssetId,
    variant: AssetVariant,
    payload: Bytes,
) -> Result<(), String> {
    writer
        .store_asset(id, variant, payload.clone())
        .map_err(|err| format!("store_asset failed for {}: {err:?}", id.0))?;

    match lookup.lookup_asset(id, variant) {
        Ok(Some(fetched)) if fetched == payload => {}
        Ok(Some(fetched)) => {
            return Err(format!(
                "lookup_asset byte mismatch for {} ({variant:?}): expected {} bytes, got {} bytes",
                id.0,
                payload.len(),
                fetched.len()
            ));
        }
        Ok(None) => {
            return Err(format!(
                "lookup_asset returned None for stored asset {} ({variant:?})",
                id.0
            ));
        }
        Err(err) => {
            return Err(format!("lookup_asset failed for {}: {err:?}", id.0));
        }
    }

    let missing_id = AssetId(format!("{}-missing", id.0));
    match lookup.lookup_asset(&missing_id, variant) {
        Ok(None) => Ok(()),
        Ok(Some(_)) => Err(format!(
            "lookup_asset unexpectedly returned Some for missing asset {} ({variant:?})",
            missing_id.0
        )),
        Err(err) => Err(format!(
            "lookup_asset failed for missing asset {}: {err:?}",
            missing_id.0
        )),
    }
}

fn window_ssim(
    lhs_rgba: &[u8],
    rhs_rgba: &[u8],
    width: usize,
    x0: usize,
    y0: usize,
    bw: usize,
    bh: usize,
    c1: f64,
    c2: f64,
) -> f64 {
    let n = (bw * bh) as f64;
    let mut sum_x = 0.0_f64;
    let mut sum_y = 0.0_f64;
    let mut sum_xx = 0.0_f64;
    let mut sum_yy = 0.0_f64;
    let mut sum_xy = 0.0_f64;

    for y in y0..(y0 + bh) {
        let row = y * width;
        for x in x0..(x0 + bw) {
            let off = (row + x) * 4;
            let lx = 0.299 * lhs_rgba[off] as f64
                + 0.587 * lhs_rgba[off + 1] as f64
                + 0.114 * lhs_rgba[off + 2] as f64;
            let ly = 0.299 * rhs_rgba[off] as f64
                + 0.587 * rhs_rgba[off + 1] as f64
                + 0.114 * rhs_rgba[off + 2] as f64;
            sum_x += lx;
            sum_y += ly;
            sum_xx += lx * lx;
            sum_yy += ly * ly;
            sum_xy += lx * ly;
        }
    }

    let mu_x = sum_x / n;
    let mu_y = sum_y / n;
    let var_x = (sum_xx / n - mu_x * mu_x).max(0.0);
    let var_y = (sum_yy / n - mu_y * mu_y).max(0.0);
    let cov_xy = sum_xy / n - mu_x * mu_y;

    let num = (2.0 * mu_x * mu_y + c1) * (2.0 * cov_xy + c2);
    let den = (mu_x * mu_x + mu_y * mu_y + c1) * (var_x + var_y + c2);
    num / den
}

/// Computes the Structural Similarity Index Measure (SSIM) between two equal-length
/// row-major RGBA8 buffers of dimensions `width x height`. Returns a value in `[-1.0, 1.0]`
/// where `1.0` indicates identical images.
pub fn compute_ssim(lhs_rgba: &[u8], rhs_rgba: &[u8], width: u32, height: u32) -> f64 {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(4))
        .expect("image dimensions overflow");
    assert_eq!(
        lhs_rgba.len(),
        expected,
        "lhs_rgba length {} does not match {width}x{height} RGBA8 ({expected})",
        lhs_rgba.len()
    );
    assert_eq!(
        rhs_rgba.len(),
        expected,
        "rhs_rgba length {} does not match {width}x{height} RGBA8 ({expected})",
        rhs_rgba.len()
    );
    if expected == 0 {
        return 1.0;
    }

    let c1 = (0.01_f64 * 255.0).powi(2);
    let c2 = (0.03_f64 * 255.0).powi(2);
    let w = width as usize;
    let h = height as usize;
    let win = 8usize;

    if w < win || h < win {
        return window_ssim(lhs_rgba, rhs_rgba, w, 0, 0, w, h, c1, c2).clamp(-1.0, 1.0);
    }

    let mut sum = 0.0_f64;
    let mut count = 0usize;
    let mut y0 = 0usize;
    while y0 < h {
        let bh = win.min(h - y0);
        let mut x0 = 0usize;
        while x0 < w {
            let bw = win.min(w - x0);
            sum += window_ssim(lhs_rgba, rhs_rgba, w, x0, y0, bw, bh, c1, c2);
            count += 1;
            x0 += win;
        }
        y0 += win;
    }

    (sum / count as f64).clamp(-1.0, 1.0)
}

/// Computes the fraction of pixels in `[0.0, 1.0]` whose maximum RGBA channel delta
/// exceeds `channel_tolerance` between two equal-length row-major RGBA8 buffers.
pub fn pixel_diff_ratio(
    lhs_rgba: &[u8],
    rhs_rgba: &[u8],
    width: u32,
    height: u32,
    channel_tolerance: u8,
) -> f64 {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(4))
        .expect("image dimensions overflow");
    assert_eq!(
        lhs_rgba.len(),
        expected,
        "lhs_rgba length {} does not match {width}x{height} RGBA8 ({expected})",
        lhs_rgba.len()
    );
    assert_eq!(
        rhs_rgba.len(),
        expected,
        "rhs_rgba length {} does not match {width}x{height} RGBA8 ({expected})",
        rhs_rgba.len()
    );
    let total_pixels = (width as usize) * (height as usize);
    if total_pixels == 0 {
        return 0.0;
    }

    let differing = lhs_rgba
        .chunks_exact(4)
        .zip(rhs_rgba.chunks_exact(4))
        .filter(|(a, b)| {
            a[0].abs_diff(b[0])
                .max(a[1].abs_diff(b[1]))
                .max(a[2].abs_diff(b[2]))
                .max(a[3].abs_diff(b[3]))
                > channel_tolerance
        })
        .count();

    differing as f64 / total_pixels as f64
}
