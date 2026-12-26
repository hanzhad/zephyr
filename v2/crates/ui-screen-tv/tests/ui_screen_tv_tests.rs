//! Acceptance tests for the `ui-screen-tv` Rust host over `ui-scene-ir`.
//!
//! # Expected Dependencies (`v2/crates/ui-screen-tv/Cargo.toml`)
//!
//! ```toml
//! [dependencies]
//! contracts = { path = "../contracts" }
//! ui-scene-ir = { path = "../ui-scene-ir" }
//!
//! [dev-dependencies]
//! bytes.workspace = true
//! ct-screen-os-assets = { path = "../ct-screen-os-assets" }
//! ```
//!
//! # Expected Public API (`ui_screen_tv`)
//!
//! ```rust
//! use contracts::display::{UiFrame, ViewportSpec};
//! use ui_scene_ir::SceneNode;
//!
//! /// Canonical TV screens hosted by `TvScreenHost`.
//! #[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
//! pub enum TvScreen {
//!     Home,
//!     Catalog,
//!     Search,
//!     Settings,
//!     Player,
//! }
//!
//! /// Rust host building deterministic `ui-scene-ir` trees and canonical
//! /// `contracts::display::UiFrame`s for each TV screen.
//! pub struct TvScreenHost { /* ... */ }
//!
//! impl TvScreenHost {
//!     pub fn new(viewport: ViewportSpec) -> Self;
//!     pub fn viewport(&self) -> ViewportSpec;
//!     pub fn build_scene(&self, screen: TvScreen) -> SceneNode;
//!     pub fn build_frame(&self, screen: TvScreen, frame_id: u64) -> UiFrame;
//! }
//! ```
//!
//! # Screen Invariants Verified
//!
//! - All 5 screens (`Home`, `Catalog`, `Search`, `Settings`, `Player`) build
//!   non-empty `SceneNode` trees lowered verbatim via `ui_scene_ir::lower_to_frame`.
//! - Frames have deterministic viewport dimensions, matching `surface_epoch`,
//!   non-empty in-bounds draw rectangles, balanced `PushClip`/`PopClip` pairs,
//!   and pass `ct_screen_os_assets::verify_uiframe_contract`.
//! - Zero blur operations (only the 6 canonical `contracts::display::DrawOp`
//!   variants exist; no blur tokens appear in crate source).
//! - `TvScreen::Settings` emits a 2-pane layout with two distinct,
//!   non-overlapping clip panes inside the viewport.
//! - `TvScreen::Player` emits no corner clock glyph quad in the top-right
//!   corner region (`x >= width * 3 / 4` and `y < height / 8`).

use std::sync::Mutex;

use bytes::Bytes;
use contracts::common::RectU32;
use contracts::display::{
    DisplaySurfacePort, DrawOp, SurfaceError, TextureFormat, TextureKey, UiFrame, ViewportSpec,
};
use ct_screen_os_assets::verify_uiframe_contract;
use ui_scene_ir::lower_to_frame;
use ui_screen_tv::{TvScreen, TvScreenHost};

const ALL_SCREENS: [TvScreen; 5] = [
    TvScreen::Home,
    TvScreen::Catalog,
    TvScreen::Search,
    TvScreen::Settings,
    TvScreen::Player,
];

struct RecordingSurface {
    viewport: ViewportSpec,
    frames: Mutex<Vec<UiFrame>>,
}

impl RecordingSurface {
    fn new(viewport: ViewportSpec) -> Self {
        Self {
            viewport,
            frames: Mutex::new(Vec::new()),
        }
    }

    fn frames(&self) -> Vec<UiFrame> {
        self.frames.lock().unwrap().clone()
    }
}

impl DisplaySurfacePort for RecordingSurface {
    fn viewport(&self) -> ViewportSpec {
        self.viewport
    }

    fn upload_texture(
        &self,
        epoch: u64,
        _key: TextureKey,
        _w: u32,
        _h: u32,
        _fmt: TextureFormat,
        _bytes: Bytes,
    ) -> Result<(), SurfaceError> {
        if epoch != self.viewport.surface_epoch {
            return Err(SurfaceError::ContextReset {
                new_epoch: self.viewport.surface_epoch,
            });
        }
        Ok(())
    }

    fn submit_ui_frame(&self, frame: UiFrame) -> Result<(), SurfaceError> {
        if frame.surface_epoch != self.viewport.surface_epoch {
            return Err(SurfaceError::ContextReset {
                new_epoch: self.viewport.surface_epoch,
            });
        }
        self.frames.lock().unwrap().push(frame);
        Ok(())
    }
}

fn rect_within(inner: RectU32, outer: RectU32) -> bool {
    inner.width > 0
        && inner.height > 0
        && inner.x.saturating_add(inner.width) <= outer.x.saturating_add(outer.width)
        && inner.y.saturating_add(inner.height) <= outer.y.saturating_add(outer.height)
}

fn rects_overlap(a: RectU32, b: RectU32) -> bool {
    a.x < b.x.saturating_add(b.width)
        && b.x < a.x.saturating_add(a.width)
        && a.y < b.y.saturating_add(b.height)
        && b.y < a.y.saturating_add(a.height)
}

fn assert_balanced_clips(ops: &[DrawOp]) {
    let mut depth: isize = 0;
    for (idx, op) in ops.iter().enumerate() {
        match op {
            DrawOp::PushClip { .. } => depth += 1,
            DrawOp::PopClip => {
                depth -= 1;
                assert!(depth >= 0, "unbalanced PopClip at op index {idx}");
            }
            DrawOp::Rect { .. }
            | DrawOp::LinearGradient { .. }
            | DrawOp::ShadowQuad { .. }
            | DrawOp::TexturedQuad { .. } => {}
        }
    }
    assert_eq!(depth, 0, "unclosed PushClip op(s): depth={depth}");
}

fn assert_all_ops_in_bounds_and_canonical(frame: &UiFrame) {
    assert!(!frame.ops.is_empty(), "expected non-empty draw op stream");
    for (idx, op) in frame.ops.iter().enumerate() {
        match op {
            DrawOp::Rect { dst, .. }
            | DrawOp::LinearGradient { dst, .. }
            | DrawOp::ShadowQuad { dst, .. }
            | DrawOp::TexturedQuad { dst, .. } => {
                assert!(
                    rect_within(*dst, frame.viewport),
                    "op[{idx}] dst {dst:?} exceeds viewport {:?}",
                    frame.viewport
                );
            }
            DrawOp::PushClip { rect } => {
                assert!(
                    rect_within(*rect, frame.viewport),
                    "op[{idx}] clip {rect:?} exceeds viewport {:?}",
                    frame.viewport
                );
            }
            DrawOp::PopClip => {}
        }
    }
}

fn top_level_clips(ops: &[DrawOp]) -> Vec<RectU32> {
    let mut clips = Vec::new();
    let mut depth: usize = 0;
    for op in ops {
        match op {
            DrawOp::PushClip { rect } => {
                if depth == 0 {
                    clips.push(*rect);
                }
                depth += 1;
            }
            DrawOp::PopClip => {
                depth = depth.saturating_sub(1);
            }
            _ => {}
        }
    }
    clips
}

#[test]
fn builds_valid_contract_frames_for_all_screens_via_scene_ir() {
    let viewport = ViewportSpec {
        width: 1920,
        height: 1080,
        surface_epoch: 7,
    };
    let host = TvScreenHost::new(viewport);
    assert_eq!(host.viewport(), viewport);

    let surface = RecordingSurface::new(viewport);

    for (idx, screen) in ALL_SCREENS.iter().copied().enumerate() {
        let frame_id = (idx as u64) + 1;
        let scene = host.build_scene(screen);
        let lowered = lower_to_frame(&scene, frame_id, viewport);
        let frame = host.build_frame(screen, frame_id);

        assert_eq!(
            frame, lowered,
            "{screen:?} frame must be produced via ui_scene_ir::lower_to_frame"
        );
        assert_eq!(frame.frame_id, frame_id);
        assert_eq!(frame.surface_epoch, viewport.surface_epoch);
        assert_eq!(
            frame.viewport,
            RectU32 {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            }
        );

        assert_balanced_clips(&frame.ops);
        assert_all_ops_in_bounds_and_canonical(&frame);

        let verdict = verify_uiframe_contract(&surface, &frame);
        assert!(
            verdict.is_ok(),
            "verify_uiframe_contract failed for {screen:?}: {verdict:?}"
        );
    }

    assert_eq!(surface.frames().len(), ALL_SCREENS.len());
}

#[test]
fn screen_frames_are_deterministic_across_repeated_builds_and_viewports() {
    for viewport in [
        ViewportSpec {
            width: 1920,
            height: 1080,
            surface_epoch: 1,
        },
        ViewportSpec {
            width: 1280,
            height: 720,
            surface_epoch: 2,
        },
    ] {
        let host = TvScreenHost::new(viewport);
        for screen in ALL_SCREENS {
            let first = host.build_frame(screen, 42);
            let second = host.build_frame(screen, 42);
            assert_eq!(first, second, "{screen:?} frame must be deterministic");
            assert_eq!(first.viewport.width, viewport.width);
            assert_eq!(first.viewport.height, viewport.height);
            assert_all_ops_in_bounds_and_canonical(&first);
        }
    }
}

#[test]
fn settings_screen_uses_two_non_overlapping_panes() {
    let viewport = ViewportSpec {
        width: 1920,
        height: 1080,
        surface_epoch: 3,
    };
    let host = TvScreenHost::new(viewport);
    let frame = host.build_frame(TvScreen::Settings, 10);

    assert_balanced_clips(&frame.ops);
    assert_all_ops_in_bounds_and_canonical(&frame);

    let panes = top_level_clips(&frame.ops);
    assert_eq!(
        panes.len(),
        2,
        "Settings screen must expose exactly 2 top-level clip panes, got {}: {panes:?}",
        panes.len()
    );
    assert!(
        !rects_overlap(panes[0], panes[1]),
        "Settings panes must not overlap: left={:?}, right={:?}",
        panes[0],
        panes[1]
    );
    assert!(
        panes[0].x < panes[1].x,
        "expected left-to-right 2-pane Settings layout, got left={:?}, right={:?}",
        panes[0],
        panes[1]
    );
}

#[test]
fn player_screen_has_no_corner_clock_glyph_in_top_right() {
    let viewport = ViewportSpec {
        width: 1920,
        height: 1080,
        surface_epoch: 4,
    };
    let host = TvScreenHost::new(viewport);
    let frame = host.build_frame(TvScreen::Player, 20);

    assert_balanced_clips(&frame.ops);
    assert_all_ops_in_bounds_and_canonical(&frame);

    let corner_x = viewport.width * 3 / 4;
    let corner_y_limit = viewport.height / 8;

    for (idx, op) in frame.ops.iter().enumerate() {
        if let DrawOp::TexturedQuad {
            key: TextureKey::GlyphAtlas(_),
            dst,
            ..
        } = op
        {
            let in_top_right_corner = dst.x >= corner_x && dst.y < corner_y_limit;
            assert!(
                !in_top_right_corner,
                "Player op[{idx}] places glyph quad {dst:?} in top-right corner clock zone (x >= {corner_x}, y < {corner_y_limit})"
            );
        }
    }
}

#[test]
fn screens_produce_distinct_draw_op_streams() {
    let viewport = ViewportSpec {
        width: 1920,
        height: 1080,
        surface_epoch: 1,
    };
    let host = TvScreenHost::new(viewport);
    let frames: Vec<UiFrame> = ALL_SCREENS
        .iter()
        .map(|screen| host.build_frame(*screen, 1))
        .collect();

    for i in 0..frames.len() {
        for j in (i + 1)..frames.len() {
            assert_ne!(
                frames[i].ops, frames[j].ops,
                "{:?} and {:?} must produce distinct draw op streams",
                ALL_SCREENS[i], ALL_SCREENS[j]
            );
        }
    }
}
