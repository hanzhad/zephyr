//! Acceptance tests for lowering `ui_scene_ir::SceneNode` trees into canonical
//! `contracts::display::UiFrame` / `DrawOp` streams.
//!
//! # Expected Dependencies (`v2/crates/ui-scene-ir/Cargo.toml`)
//!
//! ```toml
//! [dependencies]
//! contracts = { path = "../contracts" }
//!
//! [dev-dependencies]
//! bytes.workspace = true
//! ct-screen-os-assets = { path = "../ct-screen-os-assets" }
//! ```
//!
//! # Expected Public API (`ui_scene_ir`)
//!
//! ```rust
//! use contracts::common::RectU32;
//! use contracts::display::{ColorRgba, TextureKey, UiFrame, UvRect, ViewportSpec};
//!
//! /// Framework-agnostic UI scene node tree lowered into canonical `DrawOp` streams.
//! #[derive(Clone, Debug, PartialEq)]
//! pub enum SceneNode {
//!     /// Logical grouping container with no direct draw op of its own.
//!     Group { children: Vec<SceneNode> },
//!     /// Solid rounded rectangle.
//!     Rect {
//!         dst: RectU32,
//!         color: ColorRgba,
//!         radius: f32,
//!     },
//!     /// Two-stop linear gradient quad.
//!     LinearGradient {
//!         dst: RectU32,
//!         start: ColorRgba,
//!         end: ColorRgba,
//!         angle_deg: f32,
//!     },
//!     /// Drop shadow quad.
//!     ShadowQuad {
//!         dst: RectU32,
//!         color: ColorRgba,
//!         spread: f32,
//!         radius: f32,
//!     },
//!     /// Textured quad referencing either an uploaded asset or glyph atlas page.
//!     TexturedQuad {
//!         key: TextureKey,
//!         src_uv: UvRect,
//!         dst: RectU32,
//!         tint: ColorRgba,
//!     },
//!     /// Clipping region wrapping child nodes in balanced `PushClip` / `PopClip`.
//!     Clip {
//!         rect: RectU32,
//!         children: Vec<SceneNode>,
//!     },
//! }
//!
//! /// Lowers a `SceneNode` tree into a canonical `contracts::display::UiFrame`.
//! pub fn lower_to_frame(root: &SceneNode, frame_id: u64, viewport: ViewportSpec) -> UiFrame;
//! ```

use std::sync::Mutex;

use bytes::Bytes;
use contracts::common::{AssetId, AssetVariant, RectU32};
use contracts::display::{
    ColorRgba, DisplaySurfacePort, DrawOp, SurfaceError, TextureFormat, TextureKey, UiFrame,
    UvRect, ViewportSpec,
};
use ct_screen_os_assets::verify_uiframe_contract;
use ui_scene_ir::{lower_to_frame, SceneNode};

#[derive(Clone, Debug, PartialEq, Eq)]
struct UploadedTexture {
    epoch: u64,
    key: TextureKey,
    format: TextureFormat,
    len: usize,
}

struct RecordingSurfaceState {
    viewport: ViewportSpec,
    uploads: Vec<UploadedTexture>,
    frames: Vec<UiFrame>,
}

struct RecordingSurface {
    state: Mutex<RecordingSurfaceState>,
}

impl RecordingSurface {
    fn new(viewport: ViewportSpec) -> Self {
        Self {
            state: Mutex::new(RecordingSurfaceState {
                viewport,
                uploads: Vec::new(),
                frames: Vec::new(),
            }),
        }
    }

    fn uploads(&self) -> Vec<UploadedTexture> {
        self.state.lock().unwrap().uploads.clone()
    }

    fn frames(&self) -> Vec<UiFrame> {
        self.state.lock().unwrap().frames.clone()
    }
}

impl DisplaySurfacePort for RecordingSurface {
    fn viewport(&self) -> ViewportSpec {
        self.state.lock().unwrap().viewport
    }

    fn upload_texture(
        &self,
        epoch: u64,
        key: TextureKey,
        _w: u32,
        _h: u32,
        fmt: TextureFormat,
        bytes: Bytes,
    ) -> Result<(), SurfaceError> {
        let mut state = self.state.lock().unwrap();
        if epoch != state.viewport.surface_epoch {
            return Err(SurfaceError::ContextReset {
                new_epoch: state.viewport.surface_epoch,
            });
        }
        state.uploads.push(UploadedTexture {
            epoch,
            key,
            format: fmt,
            len: bytes.len(),
        });
        Ok(())
    }

    fn submit_ui_frame(&self, frame: UiFrame) -> Result<(), SurfaceError> {
        let mut state = self.state.lock().unwrap();
        if frame.surface_epoch != state.viewport.surface_epoch {
            return Err(SurfaceError::ContextReset {
                new_epoch: state.viewport.surface_epoch,
            });
        }
        state.frames.push(frame);
        Ok(())
    }
}

fn rect(x: u32, y: u32, width: u32, height: u32) -> RectU32 {
    RectU32 {
        x,
        y,
        width,
        height,
    }
}

fn rgba(r: u8, g: u8, b: u8, a: u8) -> ColorRgba {
    ColorRgba { r, g, b, a }
}

fn full_uv() -> UvRect {
    UvRect {
        u0: 0.0,
        v0: 0.0,
        u1: 1.0,
        v1: 1.0,
    }
}

fn assert_balanced_clips(ops: &[DrawOp]) {
    let mut depth: isize = 0;
    for (idx, op) in ops.iter().enumerate() {
        match op {
            DrawOp::PushClip { .. } => depth += 1,
            DrawOp::PopClip => {
                depth -= 1;
                assert!(
                    depth >= 0,
                    "PopClip at op index {idx} underflowed clip stack"
                );
            }
            DrawOp::Rect { .. }
            | DrawOp::LinearGradient { .. }
            | DrawOp::ShadowQuad { .. }
            | DrawOp::TexturedQuad { .. } => {}
        }
    }
    assert_eq!(depth, 0, "unclosed PushClip op(s) remaining: {depth}");
}

fn build_all_variants_scene() -> SceneNode {
    SceneNode::Group {
        children: vec![
            SceneNode::Rect {
                dst: rect(0, 0, 1920, 1080),
                color: rgba(16, 20, 28, 255),
                radius: 0.0,
            },
            SceneNode::LinearGradient {
                dst: rect(0, 0, 1920, 320),
                start: rgba(10, 14, 22, 220),
                end: rgba(10, 14, 22, 0),
                angle_deg: 180.0,
            },
            SceneNode::Clip {
                rect: rect(64, 64, 640, 360),
                children: vec![
                    SceneNode::ShadowQuad {
                        dst: rect(80, 80, 320, 180),
                        color: rgba(0, 0, 0, 160),
                        spread: 12.0,
                        radius: 16.0,
                    },
                    SceneNode::TexturedQuad {
                        key: TextureKey::Asset {
                            id: AssetId("poster-01".to_string()),
                            variant: AssetVariant::Poster,
                        },
                        src_uv: full_uv(),
                        dst: rect(80, 80, 320, 180),
                        tint: rgba(255, 255, 255, 255),
                    },
                    SceneNode::TexturedQuad {
                        key: TextureKey::GlyphAtlas(0),
                        src_uv: UvRect {
                            u0: 0.0,
                            v0: 0.0,
                            u1: 0.25,
                            v1: 0.25,
                        },
                        dst: rect(96, 280, 128, 32),
                        tint: rgba(240, 244, 255, 255),
                    },
                ],
            },
        ],
    }
}

#[test]
fn lowers_all_six_canonical_draw_op_variants_in_order() {
    let viewport = ViewportSpec {
        width: 1920,
        height: 1080,
        surface_epoch: 7,
    };
    let scene = build_all_variants_scene();

    let frame = lower_to_frame(&scene, 42, viewport);

    assert_eq!(frame.frame_id, 42);
    assert_eq!(frame.surface_epoch, 7);
    assert_eq!(frame.viewport, rect(0, 0, 1920, 1080));
    assert_balanced_clips(&frame.ops);

    let expected_ops = vec![
        DrawOp::Rect {
            dst: rect(0, 0, 1920, 1080),
            color: rgba(16, 20, 28, 255),
            radius: 0.0,
        },
        DrawOp::LinearGradient {
            dst: rect(0, 0, 1920, 320),
            start: rgba(10, 14, 22, 220),
            end: rgba(10, 14, 22, 0),
            angle_deg: 180.0,
        },
        DrawOp::PushClip {
            rect: rect(64, 64, 640, 360),
        },
        DrawOp::ShadowQuad {
            dst: rect(80, 80, 320, 180),
            color: rgba(0, 0, 0, 160),
            spread: 12.0,
            radius: 16.0,
        },
        DrawOp::TexturedQuad {
            key: TextureKey::Asset {
                id: AssetId("poster-01".to_string()),
                variant: AssetVariant::Poster,
            },
            src_uv: full_uv(),
            dst: rect(80, 80, 320, 180),
            tint: rgba(255, 255, 255, 255),
        },
        DrawOp::TexturedQuad {
            key: TextureKey::GlyphAtlas(0),
            src_uv: UvRect {
                u0: 0.0,
                v0: 0.0,
                u1: 0.25,
                v1: 0.25,
            },
            dst: rect(96, 280, 128, 32),
            tint: rgba(240, 244, 255, 255),
        },
        DrawOp::PopClip,
    ];

    assert_eq!(frame.ops, expected_ops);

    let mut saw_rect = false;
    let mut saw_gradient = false;
    let mut saw_shadow = false;
    let mut saw_textured = false;
    let mut saw_push_clip = false;
    let mut saw_pop_clip = false;
    for op in &frame.ops {
        match op {
            DrawOp::Rect { .. } => saw_rect = true,
            DrawOp::LinearGradient { .. } => saw_gradient = true,
            DrawOp::ShadowQuad { .. } => saw_shadow = true,
            DrawOp::TexturedQuad { .. } => saw_textured = true,
            DrawOp::PushClip { .. } => saw_push_clip = true,
            DrawOp::PopClip => saw_pop_clip = true,
        }
    }
    assert!(
        saw_rect && saw_gradient && saw_shadow && saw_textured && saw_push_clip && saw_pop_clip,
        "expected all 6 canonical DrawOp variants to be emitted"
    );
}

#[test]
fn lowered_frame_passes_ct_screen_os_assets_contract() {
    let viewport = ViewportSpec {
        width: 1920,
        height: 1080,
        surface_epoch: 11,
    };
    let surface = RecordingSurface::new(viewport);
    let scene = build_all_variants_scene();

    let frame = lower_to_frame(&scene, 100, viewport);
    let verdict = verify_uiframe_contract(&surface, &frame);
    assert!(
        verdict.is_ok(),
        "verify_uiframe_contract rejected lowered frame: {verdict:?}"
    );

    let uploads = surface.uploads();
    assert_eq!(uploads.len(), 2);
    assert_eq!(uploads[0].epoch, 11);
    assert_eq!(uploads[0].format, TextureFormat::Rgba8);
    assert!(matches!(uploads[0].key, TextureKey::Asset { .. }));
    assert!(uploads[0].len > 0);
    assert_eq!(uploads[1].epoch, 11);
    assert_eq!(uploads[1].format, TextureFormat::Alpha8);
    assert_eq!(uploads[1].key, TextureKey::GlyphAtlas(0));
    assert!(uploads[1].len > 0);

    let frames = surface.frames();
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0], frame);
}

#[test]
fn nested_and_empty_clips_stay_balanced() {
    let viewport = ViewportSpec {
        width: 1280,
        height: 720,
        surface_epoch: 3,
    };
    let scene = SceneNode::Clip {
        rect: rect(0, 0, 1280, 720),
        children: vec![
            SceneNode::Clip {
                rect: rect(10, 10, 200, 100),
                children: vec![],
            },
            SceneNode::Group {
                children: vec![SceneNode::Clip {
                    rect: rect(20, 20, 400, 300),
                    children: vec![SceneNode::Rect {
                        dst: rect(30, 30, 100, 50),
                        color: rgba(255, 128, 0, 255),
                        radius: 8.0,
                    }],
                }],
            },
        ],
    };

    let frame = lower_to_frame(&scene, 5, viewport);

    assert_balanced_clips(&frame.ops);
    assert_eq!(
        frame.ops,
        vec![
            DrawOp::PushClip {
                rect: rect(0, 0, 1280, 720)
            },
            DrawOp::PushClip {
                rect: rect(10, 10, 200, 100)
            },
            DrawOp::PopClip,
            DrawOp::PushClip {
                rect: rect(20, 20, 400, 300)
            },
            DrawOp::Rect {
                dst: rect(30, 30, 100, 50),
                color: rgba(255, 128, 0, 255),
                radius: 8.0,
            },
            DrawOp::PopClip,
            DrawOp::PopClip,
        ]
    );

    let surface = RecordingSurface::new(viewport);
    assert!(verify_uiframe_contract(&surface, &frame).is_ok());
}

#[test]
fn preserves_surface_epoch_and_detects_mismatch() {
    let frame_viewport = ViewportSpec {
        width: 1920,
        height: 1080,
        surface_epoch: 5,
    };
    let surface_viewport = ViewportSpec {
        width: 1920,
        height: 1080,
        surface_epoch: 6,
    };
    let surface = RecordingSurface::new(surface_viewport);
    let scene = SceneNode::Group {
        children: vec![SceneNode::Rect {
            dst: rect(0, 0, 100, 100),
            color: rgba(12, 34, 56, 255),
            radius: 4.0,
        }],
    };

    let frame = lower_to_frame(&scene, 9, frame_viewport);
    assert_eq!(frame.surface_epoch, 5);

    let err = verify_uiframe_contract(&surface, &frame)
        .expect_err("expected verify_uiframe_contract to reject mismatched surface_epoch");
    assert!(
        err.contains("surface_epoch"),
        "expected error mentioning surface_epoch, got: {err}"
    );
}

#[test]
fn empty_group_lowers_to_valid_empty_frame() {
    let viewport = ViewportSpec {
        width: 1920,
        height: 1080,
        surface_epoch: 1,
    };
    let scene = SceneNode::Group { children: vec![] };

    let frame = lower_to_frame(&scene, 0, viewport);

    assert_eq!(frame.frame_id, 0);
    assert_eq!(frame.surface_epoch, 1);
    assert_eq!(frame.viewport, rect(0, 0, 1920, 1080));
    assert!(frame.ops.is_empty());

    let surface = RecordingSurface::new(viewport);
    assert!(verify_uiframe_contract(&surface, &frame).is_ok());
}
