//! Acceptance tests for `display_sim` headless offline display simulator.
//!
//! Expected public API of `display_sim`:
//!
//! ```rust
//! use contracts::common::RectU32;
//! use contracts::display::{ColorRgba, SurfaceError, UiFrame, ViewportSpec};
//! use display::{DisplayOutput, VideoInteropToken};
//!
//! /// Default headless simulator viewport width (`1280`).
//! pub const DEFAULT_WIDTH: u32 = 1280;
//! /// Default headless simulator viewport height (`720`).
//! pub const DEFAULT_HEIGHT: u32 = 720;
//!
//! /// Offline headless `display::DisplayOutput` simulator backed by an RGBA8 framebuffer.
//! pub struct SimDisplayOutput { /* ... */ }
//!
//! impl SimDisplayOutput {
//!     /// Creates a simulator with default dimensions (`1280x720`) and `surface_epoch = 0`.
//!     pub fn new() -> Self;
//!     /// Creates a simulator with explicit pixel dimensions and `surface_epoch = 0`.
//!     pub fn with_dimensions(width: u32, height: u32) -> Self;
//!     /// Returns the current framebuffer width in pixels.
//!     pub fn width(&self) -> u32;
//!     /// Returns the current framebuffer height in pixels.
//!     pub fn height(&self) -> u32;
//!     /// Fills the entire RGBA framebuffer with `color`.
//!     pub fn clear(&self, color: ColorRgba);
//!     /// Renders all `DrawOp`s in `frame` into the RGBA framebuffer.
//!     ///
//!     /// - Returns `Err(SurfaceError::ContextReset { new_epoch })` if `frame.surface_epoch`
//!     ///   does not match the simulator's current `surface_epoch`.
//!     /// - `DrawOp::Rect`: fills `dst` clamped to the active clip/viewport with `color`.
//!     /// - `DrawOp::LinearGradient`: interpolates `start` -> `end` across `dst`
//!     ///   (`angle_deg: 0.0` runs left-to-right).
//!     /// - `DrawOp::ShadowQuad`: renders shadow color over `dst`.
//!     /// - `DrawOp::TexturedQuad`: fills `dst` using `tint` when no texture is uploaded.
//!     /// - `DrawOp::PushClip` / `DrawOp::PopClip`: maintains a clip rectangle stack
//!     ///   intersected with the viewport bounds.
//!     pub fn render_frame(&self, frame: &UiFrame) -> Result<(), SurfaceError>;
//!     /// Returns a snapshot copy of the RGBA8 framebuffer (`width * height * 4` bytes, row-major).
//!     pub fn pixels(&self) -> Vec<u8>;
//!     /// Returns the RGBA8 pixel at `(x, y)`, or `None` if out of bounds.
//!     pub fn pixel_at(&self, x: u32, y: u32) -> Option<ColorRgba>;
//!     /// Returns the number of frames successfully presented via `DisplayOutput::present_frame`.
//!     pub fn presented_frames(&self) -> usize;
//! }
//!
//! impl Default for SimDisplayOutput {
//!     fn default() -> Self;
//! }
//!
//! impl DisplayOutput for SimDisplayOutput {
//!     fn viewport(&self) -> ViewportSpec;
//!     /// Validates `epoch` (and `interop.surface_epoch()` when `Some`) against the current
//!     /// surface epoch, returning `Err(SurfaceError::ContextReset { new_epoch })` on mismatch.
//!     fn present_frame(
//!         &self,
//!         epoch: u64,
//!         dirty_rects: &[RectU32],
//!         interop: Option<&VideoInteropToken>,
//!     ) -> Result<(), SurfaceError>;
//!     fn handle_context_reset(&self, new_epoch: u64) -> ViewportSpec;
//! }
//! ```

use display::CompositorMode;
use contracts::common::{AssetId, AssetVariant, RectU32};
use contracts::display::{ColorRgba, DrawOp, SurfaceError, TextureKey, UiFrame, UvRect, ViewportSpec};
use display::{DisplayOutput, VideoInteropToken};
use display_sim::{SimDisplayOutput, DEFAULT_HEIGHT, DEFAULT_WIDTH};

const BLACK: ColorRgba = ColorRgba {
    r: 0,
    g: 0,
    b: 0,
    a: 255,
};
const RED: ColorRgba = ColorRgba {
    r: 255,
    g: 0,
    b: 0,
    a: 255,
};
const GREEN: ColorRgba = ColorRgba {
    r: 0,
    g: 255,
    b: 0,
    a: 255,
};
const BLUE: ColorRgba = ColorRgba {
    r: 0,
    g: 0,
    b: 255,
    a: 255,
};

fn assert_display_output<T: DisplayOutput + Send + Sync>() {}

fn make_frame(surface_epoch: u64, width: u32, height: u32, ops: Vec<DrawOp>) -> UiFrame {
    UiFrame {
        frame_id: 1,
        surface_epoch,
        viewport: RectU32 {
            x: 0,
            y: 0,
            width,
            height,
        },
        dirty_rects: Vec::new(),
        ops,
    }
}

#[test]
fn sim_display_output_satisfies_display_output_trait() {
    assert_display_output::<SimDisplayOutput>();
}

#[test]
fn default_dimensions_and_viewport() {
    let sim = SimDisplayOutput::new();
    assert_eq!(DEFAULT_WIDTH, 1280);
    assert_eq!(DEFAULT_HEIGHT, 720);
    assert_eq!(sim.width(), 1280);
    assert_eq!(sim.height(), 720);
    assert_eq!(
        sim.viewport(),
        ViewportSpec {
            width: 1280,
            height: 720,
            surface_epoch: 0,
        }
    );
    assert_eq!(sim.pixels().len(), 1280 * 720 * 4);
    assert_eq!(sim.presented_frames(), 0);

    let default_sim = SimDisplayOutput::default();
    assert_eq!(default_sim.viewport(), sim.viewport());
    assert_eq!(default_sim.pixels().len(), 1280 * 720 * 4);
}

#[test]
fn custom_dimensions_clear_and_pixel_bounds() {
    let sim = SimDisplayOutput::with_dimensions(8, 6);
    assert_eq!(sim.width(), 8);
    assert_eq!(sim.height(), 6);
    assert_eq!(sim.pixels().len(), 8 * 6 * 4);

    sim.clear(BLUE);
    let expected_bytes = [BLUE.r, BLUE.g, BLUE.b, BLUE.a].repeat(8 * 6);
    assert_eq!(sim.pixels(), expected_bytes);
    assert_eq!(sim.pixel_at(0, 0), Some(BLUE));
    assert_eq!(sim.pixel_at(7, 5), Some(BLUE));
    assert_eq!(sim.pixel_at(8, 0), None);
    assert_eq!(sim.pixel_at(0, 6), None);

    sim.clear(BLACK);
    assert_eq!(sim.pixel_at(3, 2), Some(BLACK));
}

#[test]
fn render_rect_draw_op_and_bounds_clamping() {
    let sim = SimDisplayOutput::with_dimensions(16, 12);
    sim.clear(BLACK);

    let frame = make_frame(
        0,
        16,
        12,
        vec![
            DrawOp::Rect {
                dst: RectU32 {
                    x: 2,
                    y: 3,
                    width: 4,
                    height: 3,
                },
                color: RED,
                radius: 0.0,
            },
            // Extends beyond viewport edge (16x12); must clamp cleanly without panic.
            DrawOp::Rect {
                dst: RectU32 {
                    x: 14,
                    y: 10,
                    width: 10,
                    height: 10,
                },
                color: GREEN,
                radius: 0.0,
            },
        ],
    );

    assert_eq!(sim.render_frame(&frame), Ok(()));
    assert_eq!(sim.pixel_at(2, 3), Some(RED));
    assert_eq!(sim.pixel_at(5, 5), Some(RED));
    assert_eq!(sim.pixel_at(1, 3), Some(BLACK));
    assert_eq!(sim.pixel_at(6, 3), Some(BLACK));
    assert_eq!(sim.pixel_at(15, 11), Some(GREEN));
    assert_eq!(sim.pixel_at(13, 10), Some(BLACK));
}

#[test]
fn render_linear_gradient_horizontal_interpolates_colors() {
    let sim = SimDisplayOutput::with_dimensions(16, 4);
    sim.clear(BLACK);

    let frame = make_frame(
        0,
        16,
        4,
        vec![DrawOp::LinearGradient {
            dst: RectU32 {
                x: 0,
                y: 0,
                width: 16,
                height: 4,
            },
            start: BLACK,
            end: RED,
            angle_deg: 0.0,
        }],
    );

    assert_eq!(sim.render_frame(&frame), Ok(()));
    let p_left = sim.pixel_at(0, 1).expect("left pixel in bounds");
    let p_mid = sim.pixel_at(8, 1).expect("mid pixel in bounds");
    let p_right = sim.pixel_at(15, 1).expect("right pixel in bounds");

    assert!(
        p_left.r < p_mid.r && p_mid.r < p_right.r,
        "expected monotonic red ramp across gradient: left={p_left:?}, mid={p_mid:?}, right={p_right:?}"
    );
    assert_eq!(p_left.a, 255);
    assert_eq!(p_right.a, 255);
}

#[test]
fn render_shadow_quad_paints_destination_region() {
    let sim = SimDisplayOutput::with_dimensions(12, 12);
    sim.clear(BLACK);

    let frame = make_frame(
        0,
        12,
        12,
        vec![DrawOp::ShadowQuad {
            dst: RectU32 {
                x: 3,
                y: 3,
                width: 6,
                height: 6,
            },
            color: BLUE,
            spread: 1.0,
            radius: 0.0,
        }],
    );

    assert_eq!(sim.render_frame(&frame), Ok(()));
    assert_ne!(sim.pixel_at(5, 5), Some(BLACK));
    assert_eq!(sim.pixel_at(0, 0), Some(BLACK));
}

#[test]
fn render_textured_quad_paints_destination_region() {
    let sim = SimDisplayOutput::with_dimensions(12, 12);
    sim.clear(BLACK);

    let frame = make_frame(
        0,
        12,
        12,
        vec![DrawOp::TexturedQuad {
            key: TextureKey::Asset {
                id: AssetId("poster-1".to_string()),
                variant: AssetVariant::Poster,
            },
            src_uv: UvRect {
                u0: 0.0,
                v0: 0.0,
                u1: 1.0,
                v1: 1.0,
            },
            dst: RectU32 {
                x: 2,
                y: 2,
                width: 4,
                height: 4,
            },
            tint: GREEN,
        }],
    );

    assert_eq!(sim.render_frame(&frame), Ok(()));
    assert_ne!(sim.pixel_at(3, 3), Some(BLACK));
    assert_eq!(sim.pixel_at(10, 10), Some(BLACK));
}

#[test]
fn render_push_clip_and_pop_clip_restrict_drawing() {
    let sim = SimDisplayOutput::with_dimensions(12, 12);
    sim.clear(BLACK);

    let frame = make_frame(
        0,
        12,
        12,
        vec![
            DrawOp::PushClip {
                rect: RectU32 {
                    x: 2,
                    y: 2,
                    width: 4,
                    height: 4,
                },
            },
            DrawOp::Rect {
                dst: RectU32 {
                    x: 0,
                    y: 0,
                    width: 10,
                    height: 10,
                },
                color: RED,
                radius: 0.0,
            },
            DrawOp::PopClip,
            DrawOp::Rect {
                dst: RectU32 {
                    x: 8,
                    y: 8,
                    width: 2,
                    height: 2,
                },
                color: GREEN,
                radius: 0.0,
            },
        ],
    );

    assert_eq!(sim.render_frame(&frame), Ok(()));
    assert_eq!(sim.pixel_at(3, 3), Some(RED));
    assert_eq!(sim.pixel_at(1, 1), Some(BLACK));
    assert_eq!(sim.pixel_at(7, 7), Some(BLACK));
    assert_eq!(sim.pixel_at(8, 8), Some(GREEN));
}

#[test]
fn render_frame_rejects_stale_surface_epoch() {
    let sim = SimDisplayOutput::with_dimensions(8, 8);
    let vp = sim.handle_context_reset(2);
    assert_eq!(vp.surface_epoch, 2);
    assert_eq!(sim.viewport().surface_epoch, 2);

    let stale_frame = make_frame(1, 8, 8, vec![]);
    assert_eq!(
        sim.render_frame(&stale_frame),
        Err(SurfaceError::ContextReset { new_epoch: 2 })
    );

    let current_frame = make_frame(2, 8, 8, vec![]);
    assert_eq!(sim.render_frame(&current_frame), Ok(()));
}

#[test]
fn present_frame_validates_epoch_interop_and_counts_frames() {
    let sim = SimDisplayOutput::with_dimensions(8, 8);
    let dirty = [RectU32 {
        x: 0,
        y: 0,
        width: 8,
        height: 8,
    }];

    assert_eq!(sim.present_frame(0, CompositorMode::UiOnly, &dirty, None), Ok(()));
    assert_eq!(sim.presented_frames(), 1);

    let valid_token = VideoInteropToken::new(7, 0);
    assert_eq!(sim.present_frame(0, CompositorMode::UiOnly, &dirty, Some(&valid_token)), Ok(()));
    assert_eq!(sim.presented_frames(), 2);

    assert_eq!(
        sim.present_frame(99, CompositorMode::UiOnly, &dirty, None),
        Err(SurfaceError::ContextReset { new_epoch: 0 })
    );
    assert_eq!(sim.presented_frames(), 2);

    let new_vp = sim.handle_context_reset(5);
    assert_eq!(
        new_vp,
        ViewportSpec {
            width: 8,
            height: 8,
            surface_epoch: 5,
        }
    );
    assert_eq!(
        sim.present_frame(5, CompositorMode::UiOnly, &dirty, Some(&valid_token)),
        Err(SurfaceError::ContextReset { new_epoch: 5 })
    );
    assert_eq!(sim.presented_frames(), 2);
}