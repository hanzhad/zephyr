//! Acceptance tests for `contracts` Part 1 (`common`, `os`, `display`).
//!
//! # Expected Dependencies (`v2/crates/contracts/Cargo.toml`)
//! - `[dependencies]`: `bytes = "1"`, `serde = { version = "1", features = ["derive"] }`
//! - `[dev-dependencies]`: `serde_json = "1"`
//!
//! # Expected Module & Type Contract
//!
//! ## `contracts::common`
//! - `pub struct AssetId(pub String);` (`Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize`)
//! - `pub enum AssetVariant { Thumb, Poster, Backdrop, Logo }` (`Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize`)
//! - `pub struct DeviceId(pub String);` (`Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize`)
//! - `pub struct PlaybackGen(pub u64);` (`Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize`)
//! - `pub struct RectU32 { pub x: u32, pub y: u32, pub width: u32, pub height: u32 }` (`Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize`)
//! - `pub enum KeyCode { Up, Down, Left, Right, Select, Back, Home, PlayPause, VolumeUp, VolumeDown, Mute }` (`Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize`)
//!
//! ## `contracts::display`
//! - `pub struct ColorRgba { pub r: u8, pub g: u8, pub b: u8, pub a: u8 }` (`Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize`)
//! - `pub struct UvRect { pub u0: f32, pub v0: f32, pub u1: f32, pub v1: f32 }` (`Copy, Clone, Debug, PartialEq, Serialize, Deserialize`)
//! - `pub enum TextureKey { Asset { id: AssetId, variant: AssetVariant }, GlyphAtlas(u32) }` (`Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize`)
//! - `pub enum TextureFormat { Rgba8, Alpha8 }` (`Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize`)
//! - `pub struct ViewportSpec { pub width: u32, pub height: u32, pub surface_epoch: u64 }` (`Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize`)
//! - `pub enum DrawOp` — EXACTLY 6 variants (NO `GlyphRun`):
//!   - `Rect { dst: RectU32, color: ColorRgba, radius: f32 }`
//!   - `LinearGradient { dst: RectU32, start: ColorRgba, end: ColorRgba, angle_deg: f32 }`
//!   - `ShadowQuad { dst: RectU32, color: ColorRgba, spread: f32, radius: f32 }`
//!   - `TexturedQuad { key: TextureKey, src_uv: UvRect, dst: RectU32, tint: ColorRgba }`
//!   - `PushClip { rect: RectU32 }`
//!   - `PopClip`
//!   (`Clone, Debug, PartialEq, Serialize, Deserialize`)
//! - `pub struct UiFrame { pub frame_id: u64, pub surface_epoch: u64, pub viewport: RectU32, pub dirty_rects: Vec<RectU32>, pub ops: Vec<DrawOp> }`
//!   (`Clone, Debug, PartialEq, Serialize, Deserialize`; MUST NOT contain `has_visible_osd`)
//! - `pub enum SurfaceError { ContextReset { new_epoch: u64 }, DeviceLost, UploadFailed { message: String } }`
//!   (`Clone, Debug, PartialEq, Eq`)
//! - `pub trait DisplaySurfacePort: Send + Sync`:
//!   - `fn viewport(&self) -> ViewportSpec;`
//!   - `fn upload_texture(&self, epoch: u64, key: TextureKey, w: u32, h: u32, fmt: TextureFormat, bytes: bytes::Bytes) -> Result<(), SurfaceError>;`
//!   - `fn submit_ui_frame(&self, frame: UiFrame) -> Result<(), SurfaceError>;`
//!
//! ## `contracts::os`
//! - `pub enum AudioOutputKind { Preferred, Bluetooth, Hdmi, Jack, Null }` (`Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize`)
//! - `pub struct AudioRoute { pub kind: AudioOutputKind, pub device_id: DeviceId, pub label: String }` (`Clone, Debug, PartialEq, Eq, Serialize, Deserialize`)
//! - `pub enum AudioError { NoHardwareMixer, DeviceUnavailable { device_id: DeviceId, reason: String }, StreamFailed { reason: String } }` (`Clone, Debug, PartialEq, Eq`)
//! - `pub enum OsEvent`:
//!   - `AudioRouteLost { device_id: DeviceId, reason: String }`
//!   - `AudioRouteChanged { route: AudioRoute, is_fallback: bool }`
//!   - `HardwareKey(KeyCode)`
//!   (`Clone, Debug, PartialEq, Eq, Serialize, Deserialize`)

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use contracts::common::{AssetId, AssetVariant, DeviceId, KeyCode, PlaybackGen, RectU32};
use contracts::display::{
    ColorRgba, DisplaySurfacePort, DrawOp, SurfaceError, TextureFormat, TextureKey, UiFrame,
    UvRect, ViewportSpec,
};
use contracts::os::{AudioError, AudioOutputKind, AudioRoute, OsEvent};

fn draw_op_tag(op: &DrawOp) -> &'static str {
    // Exhaustive match enforces the canonical 6-variant DrawOp contract (no GlyphRun).
    match op {
        DrawOp::Rect { .. } => "Rect",
        DrawOp::LinearGradient { .. } => "LinearGradient",
        DrawOp::ShadowQuad { .. } => "ShadowQuad",
        DrawOp::TexturedQuad { .. } => "TexturedQuad",
        DrawOp::PushClip { .. } => "PushClip",
        DrawOp::PopClip => "PopClip",
    }
}

fn sample_rect() -> RectU32 {
    RectU32 {
        x: 16,
        y: 32,
        width: 1920,
        height: 1080,
    }
}

fn sample_color(r: u8, g: u8, b: u8, a: u8) -> ColorRgba {
    ColorRgba { r, g, b, a }
}

fn sample_all_draw_ops() -> Vec<DrawOp> {
    vec![
        DrawOp::Rect {
            dst: RectU32 {
                x: 0,
                y: 0,
                width: 1280,
                height: 720,
            },
            color: sample_color(10, 12, 16, 255),
            radius: 0.0,
        },
        DrawOp::LinearGradient {
            dst: RectU32 {
                x: 0,
                y: 520,
                width: 1280,
                height: 200,
            },
            start: sample_color(0, 0, 0, 0),
            end: sample_color(0, 0, 0, 220),
            angle_deg: 180.0,
        },
        DrawOp::ShadowQuad {
            dst: RectU32 {
                x: 80,
                y: 120,
                width: 240,
                height: 360,
            },
            color: sample_color(0, 0, 0, 140),
            spread: 8.0,
            radius: 12.0,
        },
        DrawOp::TexturedQuad {
            key: TextureKey::Asset {
                id: AssetId("poster-42".to_string()),
                variant: AssetVariant::Poster,
            },
            src_uv: UvRect {
                u0: 0.0,
                v0: 0.0,
                u1: 1.0,
                v1: 1.0,
            },
            dst: RectU32 {
                x: 80,
                y: 120,
                width: 240,
                height: 360,
            },
            tint: sample_color(255, 255, 255, 255),
        },
        DrawOp::PushClip {
            rect: RectU32 {
                x: 40,
                y: 40,
                width: 1200,
                height: 640,
            },
        },
        DrawOp::PopClip,
    ]
}

#[derive(Default)]
struct FakeSurfaceState {
    viewport: ViewportSpec,
    textures: HashMap<TextureKey, (u32, u32, TextureFormat, Bytes)>,
    frames: Vec<UiFrame>,
}

struct FakeDisplaySurface {
    state: Mutex<FakeSurfaceState>,
}

impl FakeDisplaySurface {
    fn new(width: u32, height: u32, initial_epoch: u64) -> Self {
        Self {
            state: Mutex::new(FakeSurfaceState {
                viewport: ViewportSpec {
                    width,
                    height,
                    surface_epoch: initial_epoch,
                },
                textures: HashMap::new(),
                frames: Vec::new(),
            }),
        }
    }

    fn simulate_context_reset(&self, new_epoch: u64) {
        let mut st = self.state.lock().expect("lock poisoned");
        st.viewport.surface_epoch = new_epoch;
        st.textures.clear();
        st.frames.clear();
    }
}

impl DisplaySurfacePort for FakeDisplaySurface {
    fn viewport(&self) -> ViewportSpec {
        self.state.lock().expect("lock poisoned").viewport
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
        let mut st = self.state.lock().expect("lock poisoned");
        if epoch != st.viewport.surface_epoch {
            return Err(SurfaceError::ContextReset {
                new_epoch: st.viewport.surface_epoch,
            });
        }
        st.textures.insert(key, (w, h, fmt, bytes));
        Ok(())
    }

    fn submit_ui_frame(&self, frame: UiFrame) -> Result<(), SurfaceError> {
        let mut st = self.state.lock().expect("lock poisoned");
        if frame.surface_epoch != st.viewport.surface_epoch {
            return Err(SurfaceError::ContextReset {
                new_epoch: st.viewport.surface_epoch,
            });
        }
        st.frames.push(frame);
        Ok(())
    }
}

#[test]
fn common_ids_geometry_and_keycodes() {
    let id_a = AssetId("ch-101".to_string());
    let id_b = AssetId("ch-101".to_string());
    assert_eq!(id_a, id_b);
    assert_eq!(id_a.0, "ch-101");

    let dev = DeviceId("alsa:vc4hdmi".to_string());
    assert_eq!(dev.0, "alsa:vc4hdmi");

    let g1 = PlaybackGen(1);
    let g2 = PlaybackGen(2);
    assert!(g2 > g1);
    assert_eq!(g1.0, 1);

    let rect = sample_rect();
    assert_eq!(rect.x, 16);
    assert_eq!(rect.y, 32);
    assert_eq!(rect.width, 1920);
    assert_eq!(rect.height, 1080);

    let back = KeyCode::Back;
    assert_eq!(back, KeyCode::Back);
    assert_ne!(back, KeyCode::Select);
}

#[test]
fn draw_op_has_exact_six_canonical_variants() {
    let ops = sample_all_draw_ops();
    assert_eq!(ops.len(), 6);
    let tags: Vec<&'static str> = ops.iter().map(draw_op_tag).collect();
    assert_eq!(
        tags,
        vec![
            "Rect",
            "LinearGradient",
            "ShadowQuad",
            "TexturedQuad",
            "PushClip",
            "PopClip",
        ]
    );
}

#[test]
fn display_surface_port_supports_shared_self_bytes_and_context_reset_recovery() {
    let fake = Arc::new(FakeDisplaySurface::new(1920, 1080, 1));
    let port: Arc<dyn DisplaySurfacePort> = fake.clone();

    assert_eq!(
        port.viewport(),
        ViewportSpec {
            width: 1920,
            height: 1080,
            surface_epoch: 1,
        }
    );

    let asset_key = TextureKey::Asset {
        id: AssetId("banner-7".to_string()),
        variant: AssetVariant::Backdrop,
    };
    let glyph_key = TextureKey::GlyphAtlas(0);

    let rgba_bytes = Bytes::from_static(&[255, 0, 0, 255, 0, 255, 0, 255]);
    let alpha_bytes = Bytes::from_static(&[0, 64, 128, 255]);

    port.upload_texture(
        1,
        asset_key.clone(),
        2,
        1,
        TextureFormat::Rgba8,
        rgba_bytes.clone(),
    )
    .expect("epoch 1 rgba upload should succeed");
    port.upload_texture(
        1,
        glyph_key.clone(),
        2,
        2,
        TextureFormat::Alpha8,
        alpha_bytes.clone(),
    )
    .expect("epoch 1 alpha8 glyph atlas upload should succeed");

    let frame = UiFrame {
        frame_id: 10,
        surface_epoch: 1,
        viewport: RectU32 {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        },
        dirty_rects: vec![RectU32 {
            x: 0,
            y: 0,
            width: 640,
            height: 360,
        }],
        ops: sample_all_draw_ops(),
    };
    port.submit_ui_frame(frame.clone())
        .expect("epoch 1 frame submit should succeed");

    // Simulate EGL context recreation bumping surface_epoch 1 -> 2.
    fake.simulate_context_reset(2);

    let stale_upload = port.upload_texture(
        1,
        glyph_key.clone(),
        2,
        2,
        TextureFormat::Alpha8,
        alpha_bytes.clone(),
    );
    assert_eq!(stale_upload, Err(SurfaceError::ContextReset { new_epoch: 2 }));

    let stale_frame = port.submit_ui_frame(frame.clone());
    assert_eq!(stale_frame, Err(SurfaceError::ContextReset { new_epoch: 2 }));

    // Recovery: re-upload glyph atlas + asset and re-submit stamped with new_epoch.
    port.upload_texture(2, glyph_key, 2, 2, TextureFormat::Alpha8, alpha_bytes)
        .expect("epoch 2 glyph re-upload should succeed");
    port.upload_texture(2, asset_key, 2, 1, TextureFormat::Rgba8, rgba_bytes)
        .expect("epoch 2 asset re-upload should succeed");

    let recovered_frame = UiFrame {
        surface_epoch: 2,
        ..frame
    };
    port.submit_ui_frame(recovered_frame)
        .expect("epoch 2 frame re-submit should succeed");

    let st = fake.state.lock().expect("lock poisoned");
    assert_eq!(st.textures.len(), 2);
    assert_eq!(st.frames.len(), 1);
    assert_eq!(st.frames[0].surface_epoch, 2);
}

#[test]
fn os_events_and_audio_error_variants() {
    let lost = OsEvent::AudioRouteLost {
        device_id: DeviceId("bt:AA:BB:CC:DD:EE:FF".to_string()),
        reason: "a2dp link dropped".to_string(),
    };
    let changed = OsEvent::AudioRouteChanged {
        route: AudioRoute {
            kind: AudioOutputKind::Hdmi,
            device_id: DeviceId("alsa:vc4hdmi".to_string()),
            label: "HDMI Audio".to_string(),
        },
        is_fallback: true,
    };
    let hw_back = OsEvent::HardwareKey(KeyCode::Back);

    assert_ne!(lost, changed);
    assert_eq!(hw_back, OsEvent::HardwareKey(KeyCode::Back));

    let mixer_err = AudioError::NoHardwareMixer;
    assert_eq!(mixer_err, AudioError::NoHardwareMixer);
}

#[test]
fn serde_json_round_trip_viewport_spec_and_texture_key() {
    let vp = ViewportSpec {
        width: 1280,
        height: 720,
        surface_epoch: 3,
    };
    let vp_json = serde_json::to_string(&vp).expect("serialize ViewportSpec");
    let vp_back: ViewportSpec = serde_json::from_str(&vp_json).expect("deserialize ViewportSpec");
    assert_eq!(vp_back, vp);

    let keys = vec![
        TextureKey::Asset {
            id: AssetId("thumb-1".to_string()),
            variant: AssetVariant::Thumb,
        },
        TextureKey::GlyphAtlas(7),
    ];
    for key in keys {
        let json = serde_json::to_string(&key).expect("serialize TextureKey");
        let back: TextureKey = serde_json::from_str(&json).expect("deserialize TextureKey");
        assert_eq!(back, key);
    }
}

#[test]
fn serde_json_round_trip_draw_op_and_ui_frame() {
    let ops = sample_all_draw_ops();
    for op in &ops {
        let json = serde_json::to_string(op).expect("serialize DrawOp");
        let back: DrawOp = serde_json::from_str(&json).expect("deserialize DrawOp");
        assert_eq!(&back, op);
    }

    let frame = UiFrame {
        frame_id: 99,
        surface_epoch: 4,
        viewport: sample_rect(),
        dirty_rects: vec![RectU32 {
            x: 0,
            y: 0,
            width: 320,
            height: 180,
        }],
        ops,
    };
    let frame_value = serde_json::to_value(&frame).expect("serialize UiFrame to Value");
    assert!(
        frame_value.get("has_visible_osd").is_none(),
        "UiFrame must not carry has_visible_osd"
    );

    let frame_json = serde_json::to_string(&frame).expect("serialize UiFrame");
    let frame_back: UiFrame = serde_json::from_str(&frame_json).expect("deserialize UiFrame");
    assert_eq!(frame_back, frame);
}

#[test]
fn serde_json_round_trip_os_events() {
    let events = vec![
        OsEvent::AudioRouteLost {
            device_id: DeviceId("bt:11:22:33:44:55:66".to_string()),
            reason: "disconnected".to_string(),
        },
        OsEvent::AudioRouteChanged {
            route: AudioRoute {
                kind: AudioOutputKind::Null,
                device_id: DeviceId("null".to_string()),
                label: "Silent Fallback".to_string(),
            },
            is_fallback: true,
        },
        OsEvent::HardwareKey(KeyCode::Back),
    ];

    for ev in events {
        let json = serde_json::to_string(&ev).expect("serialize OsEvent");
        let back: OsEvent = serde_json::from_str(&json).expect("deserialize OsEvent");
        assert_eq!(back, ev);
    }
}
