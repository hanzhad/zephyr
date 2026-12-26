//! Offline cross-stream render parity tests for `ui-screen-tv` -> `display-sim`.
//!
//! # Required `[dev-dependencies]` (`v2/crates/display-sim/Cargo.toml`)
//!
//! ```toml
//! [dev-dependencies]
//! ui-screen-tv = { path = "../ui-screen-tv" }
//! ```
//!
//! # Verified Invariants (`HA-01`, `HA-06`)
//!
//! - All 5 canonical `TvScreen` variants (`Home`, `Catalog`, `Search`, `Settings`,
//!   `Player`) hosted by `TvScreenHost` render cleanly through `SimDisplayOutput`
//!   at `1280x720` with deterministic, byte-identical RGBA8 buffers.
//! - Each rendered screen produces non-blank RGBA8 output, and all 5 screens
//!   produce distinct framebuffers.
//! - `TvScreen::Settings` emits exactly 2 disjoint top-level clip panes in
//!   left-to-right order, and both panes contain non-blank pixels in the rendered
//!   framebuffer.
//! - `TvScreen::Player` emits zero corner clock glyph quads in the top-right
//!   corner (`x >= width * 3 / 4 && y < height / 8`) and paints zero pixels in
//!   that corner region.
//! - Empty/error fallback frame (zero ops over a cleared surface) renders
//!   cleanly without residual pixels or errors.
//! - Clearing back to `UiOnly` after presenting a video-sentinel frame leaves
//!   zero residual video pixels anywhere in the `1280x720` framebuffer.
//! - Zero blur operations: all `DrawOp`s are strictly canonical 6-variant ops
//!   with balanced `PushClip`/`PopClip` pairs and in-bounds rectangles, and
//!   neither `ui-screen-tv` nor `display-sim` contains blur draw ops.

use contracts::common::RectU32;
use contracts::display::{ColorRgba, DrawOp, TextureKey, UiFrame, ViewportSpec};
use display::DisplayOutput;
use display_sim::{SimDisplayOutput, DEFAULT_HEIGHT, DEFAULT_WIDTH};
use ui_screen_tv::{TvScreen, TvScreenHost};

const ALL_SCREENS: [TvScreen; 5] = [
    TvScreen::Home,
    TvScreen::Catalog,
    TvScreen::Search,
    TvScreen::Settings,
    TvScreen::Player,
];

const TRANSPARENT: ColorRgba = ColorRgba {
    r: 0,
    g: 0,
    b: 0,
    a: 0,
};

/// Distinct sentinel color simulating leftover video pixels before clearing to `UiOnly`.
const VIDEO_SENTINEL: ColorRgba = ColorRgba {
    r: 255,
    g: 0,
    b: 255,
    a: 255,
};

fn viewport_720p(surface_epoch: u64) -> ViewportSpec {
    ViewportSpec {
        width: DEFAULT_WIDTH,
        height: DEFAULT_HEIGHT,
        surface_epoch,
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
            DrawOp::Rect { .. }
            | DrawOp::LinearGradient { .. }
            | DrawOp::ShadowQuad { .. }
            | DrawOp::TexturedQuad { .. } => {}
        }
    }
    clips
}

fn assert_balanced_and_canonical(frame: &UiFrame) {
    let bounds = frame.viewport;
    let mut depth: isize = 0;
    for (idx, op) in frame.ops.iter().enumerate() {
        match op {
            DrawOp::PushClip { rect } => {
                assert!(
                    rect_within(*rect, bounds),
                    "op[{idx}] PushClip {rect:?} out of bounds {bounds:?}"
                );
                depth += 1;
            }
            DrawOp::PopClip => {
                depth -= 1;
                assert!(depth >= 0, "unbalanced PopClip at op[{idx}]");
            }
            DrawOp::Rect { dst, .. }
            | DrawOp::LinearGradient { dst, .. }
            | DrawOp::ShadowQuad { dst, .. }
            | DrawOp::TexturedQuad { dst, .. } => {
                assert!(
                    rect_within(*dst, bounds),
                    "op[{idx}] draw rect {dst:?} out of bounds {bounds:?}"
                );
            }
        }
    }
    assert_eq!(depth, 0, "unclosed PushClip ops: depth={depth}");
}

fn count_non_zero_pixels(pixels: &[u8]) -> usize {
    pixels
        .chunks_exact(4)
        .filter(|px| px[0] != 0 || px[1] != 0 || px[2] != 0 || px[3] != 0)
        .count()
}

fn count_non_zero_pixels_in_rect(sim: &SimDisplayOutput, rect: RectU32) -> usize {
    let mut count = 0usize;
    let y_end = rect.y.saturating_add(rect.height).min(sim.height());
    let x_end = rect.x.saturating_add(rect.width).min(sim.width());
    for y in rect.y..y_end {
        for x in rect.x..x_end {
            if let Some(px) = sim.pixel_at(x, y) {
                if px != TRANSPARENT {
                    count += 1;
                }
            }
        }
    }
    count
}

fn render_screen_720p(screen: TvScreen, frame_id: u64) -> (UiFrame, Vec<u8>) {
    let host = TvScreenHost::new(viewport_720p(0));
    let frame = host.build_frame(screen, frame_id);
    let sim = SimDisplayOutput::new();
    sim.clear(TRANSPARENT);
    sim.render_frame(&frame)
        .expect("render_frame must succeed for matching surface epoch");
    let dirty = [frame.viewport];
    sim.present_frame(0, &dirty, None)
        .expect("present_frame must succeed in UiOnly mode");
    assert_eq!(sim.presented_frames(), 1);
    (frame, sim.pixels())
}

#[test]
fn all_tv_screens_render_deterministically_and_non_blank_at_720p() {
    let expected_len = (DEFAULT_WIDTH as usize) * (DEFAULT_HEIGHT as usize) * 4;
    assert_eq!(DEFAULT_WIDTH, 1280);
    assert_eq!(DEFAULT_HEIGHT, 720);

    let mut rendered_buffers: Vec<(TvScreen, Vec<u8>)> = Vec::with_capacity(ALL_SCREENS.len());

    for (idx, screen) in ALL_SCREENS.iter().copied().enumerate() {
        let frame_id = (idx as u64) + 1;
        let (frame_a, pixels_a) = render_screen_720p(screen, frame_id);
        let (frame_b, pixels_b) = render_screen_720p(screen, frame_id);

        assert_eq!(frame_a, frame_b, "{screen:?} UiFrame must be deterministic");
        assert_eq!(
            pixels_a.len(),
            expected_len,
            "{screen:?} framebuffer must be 1280x720 RGBA8"
        );
        assert_eq!(
            pixels_a, pixels_b,
            "{screen:?} RGBA8 framebuffer must be byte-deterministic"
        );
        assert_balanced_and_canonical(&frame_a);
        assert!(!frame_a.ops.is_empty(), "{screen:?} must emit draw ops");

        let painted = count_non_zero_pixels(&pixels_a);
        assert!(
            painted > 0,
            "{screen:?} rendered RGBA8 framebuffer must be non-blank"
        );

        rendered_buffers.push((screen, pixels_a));
    }

    for i in 0..rendered_buffers.len() {
        for j in (i + 1)..rendered_buffers.len() {
            assert_ne!(
                rendered_buffers[i].1, rendered_buffers[j].1,
                "{:?} and {:?} must render to distinct RGBA8 buffers",
                rendered_buffers[i].0, rendered_buffers[j].0
            );
        }
    }
}

#[test]
fn settings_screen_renders_two_disjoint_non_blank_panes() {
    let host = TvScreenHost::new(viewport_720p(0));
    let frame = host.build_frame(TvScreen::Settings, 10);
    assert_balanced_and_canonical(&frame);

    let panes = top_level_clips(&frame.ops);
    assert_eq!(
        panes.len(),
        2,
        "Settings must expose exactly 2 top-level clip panes, got {panes:?}"
    );
    assert!(
        !rects_overlap(panes[0], panes[1]),
        "Settings panes must be disjoint: left={:?}, right={:?}",
        panes[0],
        panes[1]
    );
    assert!(
        panes[0].x < panes[1].x,
        "Settings panes must be ordered left-to-right: left={:?}, right={:?}",
        panes[0],
        panes[1]
    );

    let sim = SimDisplayOutput::new();
    sim.clear(TRANSPARENT);
    sim.render_frame(&frame)
        .expect("Settings frame must render at 1280x720");

    assert!(
        count_non_zero_pixels_in_rect(&sim, panes[0]) > 0,
        "Settings left pane {:?} must be non-blank",
        panes[0]
    );
    assert!(
        count_non_zero_pixels_in_rect(&sim, panes[1]) > 0,
        "Settings right pane {:?} must be non-blank",
        panes[1]
    );
}

#[test]
fn player_screen_has_zero_corner_clock_glyph_or_pixels() {
    let host = TvScreenHost::new(viewport_720p(0));
    let frame = host.build_frame(TvScreen::Player, 20);
    assert_balanced_and_canonical(&frame);

    let corner_x = DEFAULT_WIDTH * 3 / 4;
    let corner_y_limit = DEFAULT_HEIGHT / 8;
    for (idx, op) in frame.ops.iter().enumerate() {
        if let DrawOp::TexturedQuad {
            key: TextureKey::GlyphAtlas(_),
            dst,
            ..
        } = op
        {
            let in_top_right = dst.x >= corner_x && dst.y < corner_y_limit;
            assert!(
                !in_top_right,
                "Player op[{idx}] emits glyph quad {dst:?} inside top-right corner clock region"
            );
        }
    }

    let sim = SimDisplayOutput::new();
    sim.clear(TRANSPARENT);
    sim.render_frame(&frame)
        .expect("Player frame must render at 1280x720");

    let corner_rect = RectU32 {
        x: corner_x,
        y: 0,
        width: DEFAULT_WIDTH - corner_x,
        height: corner_y_limit,
    };
    assert_eq!(
        count_non_zero_pixels_in_rect(&sim, corner_rect),
        0,
        "Player top-right corner clock zone {corner_rect:?} must have zero painted pixels"
    );

    let bottom_band = RectU32 {
        x: 0,
        y: DEFAULT_HEIGHT * 3 / 4,
        width: DEFAULT_WIDTH,
        height: DEFAULT_HEIGHT / 4,
    };
    assert!(
        count_non_zero_pixels_in_rect(&sim, bottom_band) > 0,
        "Player bottom transport overlay {bottom_band:?} must be non-blank"
    );
}

#[test]
fn empty_fallback_frame_clears_cleanly_at_720p() {
    let sim = SimDisplayOutput::new();
    sim.clear(VIDEO_SENTINEL);

    let empty_frame = UiFrame {
        frame_id: 99,
        surface_epoch: 0,
        viewport: RectU32 {
            x: 0,
            y: 0,
            width: DEFAULT_WIDTH,
            height: DEFAULT_HEIGHT,
        },
        dirty_rects: Vec::new(),
        ops: Vec::new(),
    };
    assert_balanced_and_canonical(&empty_frame);

    sim.clear(TRANSPARENT);
    sim.render_frame(&empty_frame)
        .expect("empty fallback frame must render cleanly");
    assert_eq!(
        count_non_zero_pixels(&sim.pixels()),
        0,
        "cleared empty fallback frame must have zero residual pixels"
    );
}

#[test]
fn clearing_back_to_ui_only_leaves_zero_residual_video_pixels() {
    let host = TvScreenHost::new(viewport_720p(0));
    let sim = SimDisplayOutput::new();

    // Simulate active video backing + Player overlay.
    sim.clear(VIDEO_SENTINEL);
    let player_frame = host.build_frame(TvScreen::Player, 1);
    sim.render_frame(&player_frame)
        .expect("Player overlay must render over video sentinel");

    // Transition back to UiOnly: clear framebuffer and present Home with interop=None.
    sim.clear(TRANSPARENT);
    let home_frame = host.build_frame(TvScreen::Home, 2);
    sim.render_frame(&home_frame)
        .expect("Home frame must render cleanly after clearing back to UiOnly");
    sim.present_frame(0, &[home_frame.viewport], None)
        .expect("UiOnly present_frame with interop=None must succeed");

    let residual_video_pixels = sim
        .pixels()
        .chunks_exact(4)
        .filter(|px| {
            px[0] == VIDEO_SENTINEL.r
                && px[1] == VIDEO_SENTINEL.g
                && px[2] == VIDEO_SENTINEL.b
                && px[3] == VIDEO_SENTINEL.a
        })
        .count();
    assert_eq!(
        residual_video_pixels, 0,
        "clearing back to UiOnly must leave zero residual video sentinel pixels"
    );

    let (_, clean_home_pixels) = render_screen_720p(TvScreen::Home, 2);
    assert_eq!(
        sim.pixels(),
        clean_home_pixels,
        "Home rendered after clearing back to UiOnly must match a fresh Home framebuffer"
    );
}

#[test]
fn render_parity_sources_contain_zero_blur_ops() {
    let display_sim_src = include_str!("../src/lib.rs").to_ascii_lowercase();
    let ui_screen_tv_src = include_str!("../../ui-screen-tv/src/lib.rs").to_ascii_lowercase();
    assert!(
        !display_sim_src.contains("blur"),
        "display-sim must not contain blur draw operations"
    );
    assert!(
        !ui_screen_tv_src.contains("blur"),
        "ui-screen-tv must not contain blur draw operations"
    );
}
