//! Acceptance tests for the Screen <-> OS <-> Assets contract harness (`ct-screen-os-assets`).
//!
//! # Expected Dependencies (`v2/crates/ct-screen-os-assets/Cargo.toml`)
//!
//! ```toml
//! [dependencies]
//! contracts = { path = "../contracts" }
//! bytes.workspace = true
//! ```
//!
//! # Expected Public API (`ct_screen_os_assets`)
//!
//! ```rust
//! use bytes::Bytes;
//! use contracts::common::{AssetId, AssetVariant};
//! use contracts::data::{AssetLookupPort, AssetWritePort};
//! use contracts::display::{DisplaySurfacePort, UiFrame};
//!
//! /// Verifies a `UiFrame` against `surface`:
//! /// - `frame.viewport.width > 0 && frame.viewport.height > 0`
//! /// - `frame.surface_epoch == surface.viewport().surface_epoch`
//! /// - `DrawOp::PushClip` / `DrawOp::PopClip` nesting is balanced
//! /// - For every `DrawOp::TexturedQuad { key, .. }`, uploads non-empty `Bytes` via `&self`
//! ///   using `TextureFormat::Rgba8` for `TextureKey::Asset { .. }` and
//! ///   `TextureFormat::Alpha8` for `TextureKey::GlyphAtlas(_)` at `frame.surface_epoch`
//! /// - Submits `frame.clone()` via `surface.submit_ui_frame(...)` and propagates errors
//! pub fn verify_uiframe_contract(
//!     surface: &dyn DisplaySurfacePort,
//!     frame: &UiFrame,
//! ) -> Result<(), String>;
//!
//! /// Verifies recovery after `SurfaceError::ContextReset { new_epoch }`:
//! /// - Submits a minimal valid `UiFrame` with `stale_epoch`
//! /// - Requires `Err(SurfaceError::ContextReset { new_epoch })` with `new_epoch > stale_epoch`
//! /// - Confirms `surface.viewport().surface_epoch == new_epoch`
//! /// - Re-uploads both `TextureKey::Asset` (`TextureFormat::Rgba8`) and
//! ///   `TextureKey::GlyphAtlas` (`TextureFormat::Alpha8`) as `Bytes` at `new_epoch`
//! /// - Re-submits a valid `UiFrame` at `new_epoch` and returns `Ok(new_epoch)`
//! pub fn verify_context_reset_recovery(
//!     surface: &dyn DisplaySurfacePort,
//!     stale_epoch: u64,
//! ) -> Result<u64, String>;
//!
//! /// Verifies `AssetWritePort` -> `AssetLookupPort` roundtrip invariants:
//! /// - Calls `writer.store_asset(id, variant, payload.clone())`
//! /// - Calls `lookup.lookup_asset(id, variant)` and requires `Ok(Some(fetched))` with `fetched == payload`
//! /// - Calls `lookup.lookup_asset` with a distinct missing `AssetId` and requires `Ok(None)`
//! pub fn verify_asset_roundtrip(
//!     lookup: &dyn AssetLookupPort,
//!     writer: &dyn AssetWritePort,
//!     id: &AssetId,
//!     variant: AssetVariant,
//!     payload: Bytes,
//! ) -> Result<(), String>;
//! ```

use std::collections::HashMap;
use std::sync::Mutex;

use bytes::Bytes;
use contracts::common::{AssetId, AssetVariant, RectU32};
use contracts::data::{AssetLookupPort, AssetWritePort, DataError};
use contracts::display::{
    ColorRgba, DisplaySurfacePort, DrawOp, SurfaceError, TextureFormat, TextureKey, UiFrame,
    UvRect, ViewportSpec,
};
use ct_screen_os_assets::{
    verify_asset_roundtrip, verify_context_reset_recovery, verify_uiframe_contract,
};

#[derive(Clone, Debug, PartialEq, Eq)]
struct UploadedTexture {
    epoch: u64,
    key: TextureKey,
    width: u32,
    height: u32,
    format: TextureFormat,
    bytes: Bytes,
}

struct FakeDisplaySurfaceState {
    viewport: ViewportSpec,
    uploads: Vec<UploadedTexture>,
    frames: Vec<UiFrame>,
    context_reset_on_epoch: Option<(u64, u64)>,
    force_submit_error: Option<SurfaceError>,
}

struct FakeDisplaySurface {
    state: Mutex<FakeDisplaySurfaceState>,
}

impl FakeDisplaySurface {
    fn new(width: u32, height: u32, surface_epoch: u64) -> Self {
        Self {
            state: Mutex::new(FakeDisplaySurfaceState {
                viewport: ViewportSpec {
                    width,
                    height,
                    surface_epoch,
                },
                uploads: Vec::new(),
                frames: Vec::new(),
                context_reset_on_epoch: None,
                force_submit_error: None,
            }),
        }
    }

    fn arm_context_reset(&self, stale_epoch: u64, new_epoch: u64) {
        self.state.lock().unwrap().context_reset_on_epoch = Some((stale_epoch, new_epoch));
    }

    fn set_submit_error(&self, err: SurfaceError) {
        self.state.lock().unwrap().force_submit_error = Some(err);
    }

    fn uploads(&self) -> Vec<UploadedTexture> {
        self.state.lock().unwrap().uploads.clone()
    }

    fn frames(&self) -> Vec<UiFrame> {
        self.state.lock().unwrap().frames.clone()
    }
}

impl DisplaySurfacePort for FakeDisplaySurface {
    fn viewport(&self) -> ViewportSpec {
        self.state.lock().unwrap().viewport
    }

    fn upload_texture(
        &self,
        epoch: u64,
        key: TextureKey,
        w: u32,
        h: u32,
        fmt: TextureFormat,
        bytes: Bytes,
    ) -> Result<(), SurfaceError> {
        let mut state = self.state.lock().unwrap();
        if let Some((stale_epoch, new_epoch)) = state.context_reset_on_epoch {
            if epoch == stale_epoch {
                state.viewport.surface_epoch = new_epoch;
                state.context_reset_on_epoch = None;
                return Err(SurfaceError::ContextReset { new_epoch });
            }
        }
        if epoch != state.viewport.surface_epoch {
            return Err(SurfaceError::ContextReset {
                new_epoch: state.viewport.surface_epoch,
            });
        }
        state.uploads.push(UploadedTexture {
            epoch,
            key,
            width: w,
            height: h,
            format: fmt,
            bytes,
        });
        Ok(())
    }

    fn submit_ui_frame(&self, frame: UiFrame) -> Result<(), SurfaceError> {
        let mut state = self.state.lock().unwrap();
        if let Some(err) = state.force_submit_error.clone() {
            return Err(err);
        }
        if let Some((stale_epoch, new_epoch)) = state.context_reset_on_epoch {
            if frame.surface_epoch == stale_epoch {
                state.viewport.surface_epoch = new_epoch;
                state.context_reset_on_epoch = None;
                return Err(SurfaceError::ContextReset { new_epoch });
            }
        }
        if frame.surface_epoch != state.viewport.surface_epoch {
            return Err(SurfaceError::ContextReset {
                new_epoch: state.viewport.surface_epoch,
            });
        }
        state.frames.push(frame);
        Ok(())
    }
}

struct InMemoryAssetStore {
    entries: Mutex<HashMap<(AssetId, AssetVariant), Bytes>>,
}

impl InMemoryAssetStore {
    fn new() -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
        }
    }
}

impl AssetWritePort for InMemoryAssetStore {
    fn store_asset(
        &self,
        id: &AssetId,
        variant: AssetVariant,
        bytes: Bytes,
    ) -> Result<(), DataError> {
        self.entries
            .lock()
            .unwrap()
            .insert((id.clone(), variant), bytes);
        Ok(())
    }
}

impl AssetLookupPort for InMemoryAssetStore {
    fn lookup_asset(&self, id: &AssetId, variant: AssetVariant) -> Result<Option<Bytes>, DataError> {
        Ok(self
            .entries
            .lock()
            .unwrap()
            .get(&(id.clone(), variant))
            .cloned())
    }
}

struct CorruptLookupStore {
    inner: InMemoryAssetStore,
}

impl AssetWritePort for CorruptLookupStore {
    fn store_asset(
        &self,
        id: &AssetId,
        variant: AssetVariant,
        bytes: Bytes,
    ) -> Result<(), DataError> {
        self.inner.store_asset(id, variant, bytes)
    }
}

impl AssetLookupPort for CorruptLookupStore {
    fn lookup_asset(&self, id: &AssetId, variant: AssetVariant) -> Result<Option<Bytes>, DataError> {
        Ok(self
            .inner
            .lookup_asset(id, variant)?
            .map(|_| Bytes::from_static(b"corrupted-bytes")))
    }
}

fn sample_rect() -> RectU32 {
    RectU32 {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    }
}

fn sample_frame_with_all_six_draw_ops(epoch: u64) -> UiFrame {
    let dst = RectU32 {
        x: 16,
        y: 16,
        width: 320,
        height: 180,
    };
    let white = ColorRgba {
        r: 255,
        g: 255,
        b: 255,
        a: 255,
    };
    let accent = ColorRgba {
        r: 32,
        g: 128,
        b: 255,
        a: 255,
    };
    let uv = UvRect {
        u0: 0.0,
        v0: 0.0,
        u1: 1.0,
        v1: 1.0,
    };

    UiFrame {
        frame_id: 1,
        surface_epoch: epoch,
        viewport: sample_rect(),
        dirty_rects: vec![dst],
        ops: vec![
            DrawOp::PushClip { rect: dst },
            DrawOp::Rect {
                dst,
                color: white,
                radius: 8.0,
            },
            DrawOp::LinearGradient {
                dst,
                start: white,
                end: accent,
                angle_deg: 90.0,
            },
            DrawOp::ShadowQuad {
                dst,
                color: ColorRgba {
                    r: 0,
                    g: 0,
                    b: 0,
                    a: 128,
                },
                spread: 4.0,
                radius: 8.0,
            },
            DrawOp::TexturedQuad {
                key: TextureKey::Asset {
                    id: AssetId("poster-42".to_string()),
                    variant: AssetVariant::Poster,
                },
                src_uv: uv,
                dst,
                tint: white,
            },
            DrawOp::TexturedQuad {
                key: TextureKey::GlyphAtlas(7),
                src_uv: uv,
                dst,
                tint: white,
            },
            DrawOp::PopClip,
        ],
    }
}

#[test]
fn uiframe_contract_accepts_all_six_draw_op_variants_and_both_texture_formats() {
    let surface = FakeDisplaySurface::new(1920, 1080, 1);
    let frame = sample_frame_with_all_six_draw_ops(1);

    verify_uiframe_contract(&surface, &frame).expect("valid 6-op UiFrame must pass");

    let uploads = surface.uploads();
    assert!(
        uploads.iter().any(|u| {
            u.epoch == 1
                && u.format == TextureFormat::Rgba8
                && matches!(
                    &u.key,
                    TextureKey::Asset {
                        id,
                        variant: AssetVariant::Poster
                    } if id.0 == "poster-42"
                )
                && !u.bytes.is_empty()
        }),
        "expected Rgba8 upload for TextureKey::Asset"
    );
    assert!(
        uploads.iter().any(|u| {
            u.epoch == 1
                && u.format == TextureFormat::Alpha8
                && u.key == TextureKey::GlyphAtlas(7)
                && !u.bytes.is_empty()
        }),
        "expected Alpha8 upload for TextureKey::GlyphAtlas"
    );

    let frames = surface.frames();
    assert_eq!(frames, vec![frame]);
}

#[test]
fn uiframe_contract_rejects_mismatched_surface_epoch() {
    let surface = FakeDisplaySurface::new(1920, 1080, 3);
    let frame = sample_frame_with_all_six_draw_ops(2);

    assert!(verify_uiframe_contract(&surface, &frame).is_err());
    assert!(surface.frames().is_empty());
}

#[test]
fn uiframe_contract_rejects_unbalanced_clip_stack() {
    let surface = FakeDisplaySurface::new(1920, 1080, 1);

    let unclosed = UiFrame {
        frame_id: 2,
        surface_epoch: 1,
        viewport: sample_rect(),
        dirty_rects: vec![],
        ops: vec![DrawOp::PushClip {
            rect: sample_rect(),
        }],
    };
    assert!(verify_uiframe_contract(&surface, &unclosed).is_err());

    let extra_pop = UiFrame {
        frame_id: 3,
        surface_epoch: 1,
        viewport: sample_rect(),
        dirty_rects: vec![],
        ops: vec![DrawOp::PopClip],
    };
    assert!(verify_uiframe_contract(&surface, &extra_pop).is_err());
    assert!(surface.frames().is_empty());
}

#[test]
fn uiframe_contract_rejects_zero_sized_viewport() {
    let surface = FakeDisplaySurface::new(1920, 1080, 1);
    let mut frame = sample_frame_with_all_six_draw_ops(1);
    frame.viewport.width = 0;

    assert!(verify_uiframe_contract(&surface, &frame).is_err());
    assert!(surface.frames().is_empty());
}

#[test]
fn uiframe_contract_propagates_surface_submit_error() {
    let surface = FakeDisplaySurface::new(1920, 1080, 1);
    surface.set_submit_error(SurfaceError::DeviceLost);
    let frame = sample_frame_with_all_six_draw_ops(1);

    assert!(verify_uiframe_contract(&surface, &frame).is_err());
}

#[test]
fn context_reset_recovery_reuploads_and_resubmits_on_new_epoch() {
    let surface = FakeDisplaySurface::new(1920, 1080, 1);
    surface.arm_context_reset(1, 2);

    let recovered_epoch =
        verify_context_reset_recovery(&surface, 1).expect("recovery from ContextReset must pass");
    assert_eq!(recovered_epoch, 2);
    assert_eq!(surface.viewport().surface_epoch, 2);

    let uploads = surface.uploads();
    assert!(
        uploads.iter().any(|u| {
            u.epoch == 2
                && u.format == TextureFormat::Rgba8
                && matches!(u.key, TextureKey::Asset { .. })
                && !u.bytes.is_empty()
        }),
        "recovery must re-upload an Rgba8 asset texture on new_epoch"
    );
    assert!(
        uploads.iter().any(|u| {
            u.epoch == 2
                && u.format == TextureFormat::Alpha8
                && matches!(u.key, TextureKey::GlyphAtlas(_))
                && !u.bytes.is_empty()
        }),
        "recovery must re-upload an Alpha8 glyph atlas texture on new_epoch"
    );

    let frames = surface.frames();
    assert!(
        frames.iter().any(|f| f.surface_epoch == 2),
        "recovery must submit a UiFrame on new_epoch"
    );
}

#[test]
fn context_reset_recovery_rejects_non_advancing_epoch() {
    let surface = FakeDisplaySurface::new(1920, 1080, 1);
    surface.arm_context_reset(1, 1);

    assert!(verify_context_reset_recovery(&surface, 1).is_err());
}

#[test]
fn context_reset_recovery_rejects_when_no_reset_occurs() {
    let surface = FakeDisplaySurface::new(1920, 1080, 1);

    assert!(verify_context_reset_recovery(&surface, 1).is_err());
}

#[test]
fn asset_roundtrip_stores_and_fetches_exact_bytes_for_all_variants() {
    let store = InMemoryAssetStore::new();
    let id = AssetId("channel-hero".to_string());
    let cases = [
        (AssetVariant::Thumb, Bytes::from_static(b"thumb-bytes")),
        (AssetVariant::Poster, Bytes::from_static(b"poster-bytes")),
        (
            AssetVariant::Backdrop,
            Bytes::from_static(b"backdrop-bytes"),
        ),
        (AssetVariant::Logo, Bytes::from_static(b"logo-bytes")),
    ];

    for (variant, payload) in cases {
        verify_asset_roundtrip(&store, &store, &id, variant, payload.clone())
            .expect("asset roundtrip must succeed");
        let stored = store
            .lookup_asset(&id, variant)
            .expect("lookup after roundtrip must succeed");
        assert_eq!(stored, Some(payload));
    }
}

#[test]
fn asset_roundtrip_detects_mismatched_read_bytes() {
    let store = CorruptLookupStore {
        inner: InMemoryAssetStore::new(),
    };
    let id = AssetId("channel-corrupt".to_string());

    assert!(verify_asset_roundtrip(
        &store,
        &store,
        &id,
        AssetVariant::Poster,
        Bytes::from_static(b"expected-bytes"),
    )
    .is_err());
}
