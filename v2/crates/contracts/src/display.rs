//! Display surface and low-level UI frame contracts.

use bytes::Bytes;
use serde::{Deserialize, Serialize};

use crate::common::{AssetId, AssetVariant, RectU32};

/// 8-bit-per-channel RGBA color.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColorRgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

/// Normalized UV source rectangle.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UvRect {
    pub u0: f32,
    pub v0: f32,
    pub u1: f32,
    pub v1: f32,
}

/// Key identifying a texture uploaded to the display surface.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TextureKey {
    Asset { id: AssetId, variant: AssetVariant },
    GlyphAtlas(u32),
}

/// Pixel format for texture uploads.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextureFormat {
    Rgba8,
    Alpha8,
}

/// Active layer composition mode.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompositorMode {
    /// UI layer only; no video interop token is presented.
    #[default]
    UiOnly,
    /// Video layer only.
    VideoOnly,
    /// Video layer with UI/OSD overlay.
    VideoWithOsd,
}

/// Active display viewport dimensions and surface epoch.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewportSpec {
    pub width: u32,
    pub height: u32,
    pub surface_epoch: u64,
}

/// Canonical 6-variant draw operation stream.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum DrawOp {
    Rect {
        dst: RectU32,
        color: ColorRgba,
        radius: f32,
    },
    LinearGradient {
        dst: RectU32,
        start: ColorRgba,
        end: ColorRgba,
        angle_deg: f32,
    },
    ShadowQuad {
        dst: RectU32,
        color: ColorRgba,
        spread: f32,
        radius: f32,
    },
    TexturedQuad {
        key: TextureKey,
        src_uv: UvRect,
        dst: RectU32,
        tint: ColorRgba,
    },
    PushClip {
        rect: RectU32,
    },
    PopClip,
}

/// Single UI frame submitted to a [DisplaySurfacePort].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiFrame {
    pub frame_id: u64,
    pub surface_epoch: u64,
    pub viewport: RectU32,
    pub dirty_rects: Vec<RectU32>,
    pub ops: Vec<DrawOp>,
}

/// Errors returned by [DisplaySurfacePort] operations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SurfaceError {
    ContextReset { new_epoch: u64 },
    DeviceLost,
    UploadFailed { message: String },
}

/// Pure trait boundary for display surface texture uploads and frame submission.
pub trait DisplaySurfacePort: Send + Sync {
    fn viewport(&self) -> ViewportSpec;

    fn upload_texture(
        &self,
        epoch: u64,
        key: TextureKey,
        w: u32,
        h: u32,
        fmt: TextureFormat,
        bytes: Bytes,
    ) -> Result<(), SurfaceError>;

    fn submit_ui_frame(&self, frame: UiFrame) -> Result<(), SurfaceError>;
}