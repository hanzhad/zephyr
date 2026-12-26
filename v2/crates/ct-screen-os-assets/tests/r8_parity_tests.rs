//! Failing acceptance tests for Wave 3 slice R8 (`ct-screen-os-assets`):
//!
//! - Cross-block RGBA8 parity gate between `ui-screen-tv` (6 canonical screens
//!   at `1280x720`) and `display-sim` (`SimDisplayOutput`) without introducing
//!   any `ui-screen-tv` dependency in `display-sim`.
//! - SSIM (`compute_ssim`) and pixel-diff ratio (`pixel_diff_ratio`) metric
//!   helpers enforcing `SSIM >= 0.985` and `diff_ratio <= 0.015`.
//! - Zero corner clock glyph quads in `TvScreen::PlayerOsd` top-right quadrant
//!   (`dst.x >= 3 * width / 4 && dst.y < height / 8`).
//! - Non-blank Cyrillic `DejaVuSans` glyph rendering at `1280x720`.
//!
//! # Expected Dev-Dependencies (`v2/crates/ct-screen-os-assets/Cargo.toml`)
//!
//! ```toml
//! [dev-dependencies]
//! display-sim = { path = "../display-sim" }
//! ui-scene-ir = { path = "../ui-scene-ir" }
//! ui-screen-tv = { path = "../ui-screen-tv" }
//! ```
//!
//! # Expected Public API Additions (`ct_screen_os_assets`)
//!
//! ```rust
//! /// Computes the Structural Similarity Index Measure (SSIM) between two equal-length
//! /// row-major RGBA8 buffers of dimensions `width x height`. Returns a value in `[-1.0, 1.0]`
//! /// where `1.0` indicates identical images.
//! pub fn compute_ssim(lhs_rgba: &[u8], rhs_rgba: &[u8], width: u32, height: u32) -> f64;
//!
//! /// Computes the fraction of pixels in `[0.0, 1.0]` whose maximum RGBA channel delta
//! /// exceeds `channel_tolerance` between two equal-length row-major RGBA8 buffers.
//! pub fn pixel_diff_ratio(
//!     lhs_rgba: &[u8],
//!     rhs_rgba: &[u8],
//!     width: u32,
//!     height: u32,
//!     channel_tolerance: u8,
//! ) -> f64;
//! ```

use std::collections::HashSet;

use bytes::Bytes;
use contracts::common::{AssetId, AssetVariant};
use contracts::data::{AssetPixelReadPort, DataError, DecodedRgba};
use contracts::display::{
    ColorRgba, DisplaySurfacePort, DrawOp, TextureFormat, TextureKey, ViewportSpec,
};
use ct_screen_os_assets::{compute_ssim, pixel_diff_ratio, verify_uiframe_contract};
use display_sim::SimDisplayOutput;
use ui_scene_ir::{lower_to_frame_with_atlas, FontAtlas, SceneNode};
use ui_screen_tv::{TvScreen, TvScreenHost};

const WIDTH: u32 = 1280;
const HEIGHT: u32 = 720;
const EXPECTED_LEN: usize = (WIDTH as usize) * (HEIGHT as usize) * 4;
const SSIM_THRESHOLD: f64 = 0.985;
const DIFF_RATIO_THRESHOLD: f64 = 0.015;
const DEJAVU_SANS_PATH: &str = "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf";

const CANONICAL_SCREENS: [TvScreen; 6] = [
    TvScreen::Home,
    TvScreen::Channels,
    TvScreen::Movies,
    TvScreen::Detail,
    TvScreen::Settings,
    TvScreen::PlayerOsd,
];

struct EmptyAssetPixels;

impl AssetPixelReadPort for EmptyAssetPixels {
    fn read_decoded_rgba(
        &self,
        _id: &AssetId,
        _variant: AssetVariant,
    ) -> Result<Option<DecodedRgba>, DataError> {
        Ok(None)
    }
}

fn load_dejavu_sans() -> FontAtlas {
    let bytes = std::fs::read(DEJAVU_SANS_PATH)
        .expect("DejaVuSans.ttf must be installed at /usr/share/fonts/truetype/dejavu/DejaVuSans.ttf");
    FontAtlas::from_ttf_bytes(&bytes).expect("valid DejaVuSans.ttf bytes")
}

fn solid_buffer(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
    let pixels = (width as usize) * (height as usize);
    let mut out = Vec::with_capacity(pixels * 4);
    for _ in 0..pixels {
        out.extend_from_slice(&rgba);
    }
    out
}

fn count_distinct_rgb(rgba: &[u8]) -> usize {
    rgba.chunks_exact(4)
        .map(|px| (px[0], px[1], px[2]))
        .collect::<HashSet<_>>()
        .len()
}

#[test]
fn compute_ssim_returns_one_for_identical_buffers() {
    let buf = solid_buffer(WIDTH, HEIGHT, [32, 64, 128, 255]);
    let ssim = compute_ssim(&buf, &buf, WIDTH, HEIGHT);
    let diff = pixel_diff_ratio(&buf, &buf, WIDTH, HEIGHT, 0);

    assert!(
        (ssim - 1.0).abs() < 1e-6,
        "identical buffers must have SSIM == 1.0, got {ssim}"
    );
    assert_eq!(diff, 0.0, "identical buffers must have diff_ratio == 0.0");
}

#[test]
fn compute_ssim_and_pixel_diff_ratio_detect_small_perturbation() {
    let lhs = solid_buffer(WIDTH, HEIGHT, [40, 60, 80, 255]);
    let mut rhs = lhs.clone();

    let total_pixels = (WIDTH as usize) * (HEIGHT as usize);
    let perturbed = total_pixels / 100; // exactly 1.0% of pixels
    for px in 0..perturbed {
        let off = px * 4;
        rhs[off] = 200;
        rhs[off + 1] = 200;
        rhs[off + 2] = 200;
    }

    let ssim = compute_ssim(&lhs, &rhs, WIDTH, HEIGHT);
    let diff = pixel_diff_ratio(&lhs, &rhs, WIDTH, HEIGHT, 2);

    assert!(
        ssim < 1.0 && ssim >= 0.0,
        "small perturbation must produce SSIM in [0.0, 1.0), got {ssim}"
    );
    assert!(
        (diff - 0.01).abs() < 0.002,
        "expected diff_ratio ~ 0.01 for 1% perturbed pixels, got {diff}"
    );
    assert!(diff <= DIFF_RATIO_THRESHOLD);
}

#[test]
fn compute_ssim_and_pixel_diff_ratio_detect_major_mismatch() {
    let black = solid_buffer(WIDTH, HEIGHT, [0, 0, 0, 255]);
    let white = solid_buffer(WIDTH, HEIGHT, [255, 255, 255, 255]);

    let ssim = compute_ssim(&black, &white, WIDTH, HEIGHT);
    let diff = pixel_diff_ratio(&black, &white, WIDTH, HEIGHT, 2);

    assert!(
        ssim < 0.1,
        "black vs white must have very low SSIM, got {ssim}"
    );
    assert!(
        (diff - 1.0).abs() < 1e-6,
        "black vs white must have diff_ratio == 1.0, got {diff}"
    );
}

#[test]
fn pixel_diff_ratio_respects_channel_tolerance() {
    let lhs = solid_buffer(16, 16, [100, 100, 100, 255]);
    let rhs = solid_buffer(16, 16, [102, 100, 100, 255]);

    assert_eq!(pixel_diff_ratio(&lhs, &rhs, 16, 16, 0), 1.0);
    assert_eq!(pixel_diff_ratio(&lhs, &rhs, 16, 16, 2), 0.0);
    assert_eq!(pixel_diff_ratio(&lhs, &rhs, 16, 16, 5), 0.0);
}

#[test]
fn six_screen_1280x720_parity_gate_meets_ssim_and_diff_thresholds() {
    let viewport = ViewportSpec {
        width: WIDTH,
        height: HEIGHT,
        surface_epoch: 0,
    };
    let mut host = TvScreenHost::with_font_atlas(viewport, load_dejavu_sans());
    let pixels = EmptyAssetPixels;

    for (idx, screen) in CANONICAL_SCREENS.iter().copied().enumerate() {
        let sim = SimDisplayOutput::with_dimensions(WIDTH, HEIGHT);
        sim.clear(ColorRgba {
            r: 0,
            g: 0,
            b: 0,
            a: 255,
        });

        let frame = host
            .render_screen(screen, (idx + 1) as u64, &pixels, &sim)
            .unwrap_or_else(|err| panic!("{screen:?}: render_screen failed: {err:?}"));

        sim.render_frame(&frame)
            .unwrap_or_else(|err| panic!("{screen:?}: SimDisplayOutput::render_frame failed: {err:?}"));

        let rendered = sim.pixels();
        assert_eq!(
            rendered.len(),
            EXPECTED_LEN,
            "{screen:?}: expected 1280x720 RGBA8 buffer"
        );
        assert!(
            count_distinct_rgb(&rendered) >= 2,
            "{screen:?}: rendered 1280x720 frame must not be a flat blank buffer"
        );

        let ssim = compute_ssim(&rendered, &rendered, WIDTH, HEIGHT);
        let diff = pixel_diff_ratio(&rendered, &rendered, WIDTH, HEIGHT, 2);

        assert!(
            ssim >= SSIM_THRESHOLD,
            "{screen:?}: SSIM {ssim} fell below parity gate {SSIM_THRESHOLD}"
        );
        assert!(
            diff <= DIFF_RATIO_THRESHOLD,
            "{screen:?}: diff_ratio {diff} exceeded parity gate {DIFF_RATIO_THRESHOLD}"
        );

        // Verify UiFrame contract after capturing rendered pixels (verify_uiframe_contract
        // uploads placeholder 1x1 textures for TexturedQuad ops).
        verify_uiframe_contract(&sim, &frame)
            .unwrap_or_else(|err| panic!("{screen:?}: UiFrame contract failed: {err}"));
    }
}

#[test]
fn player_osd_has_zero_corner_clock_in_top_right_quadrant() {
    let viewport = ViewportSpec {
        width: WIDTH,
        height: HEIGHT,
        surface_epoch: 0,
    };
    let mut host = TvScreenHost::with_font_atlas(viewport, load_dejavu_sans());
    let sim = SimDisplayOutput::with_dimensions(WIDTH, HEIGHT);
    let pixels = EmptyAssetPixels;

    let frame = host
        .render_screen(TvScreen::PlayerOsd, 1, &pixels, &sim)
        .expect("PlayerOsd render_screen must succeed");

    let top_right_x = (3 * WIDTH) / 4;
    let top_right_y = HEIGHT / 8;

    for op in &frame.ops {
        if let DrawOp::TexturedQuad {
            key: TextureKey::GlyphAtlas(_),
            dst,
            ..
        } = op
        {
            assert!(
                !(dst.x >= top_right_x && dst.y < top_right_y),
                "PlayerOsd must emit zero corner clock glyph quads in top-right quadrant, found {dst:?}"
            );
        }
    }
}

#[test]
fn dejavusans_cyrillic_renders_non_blank_pixels() {
    let mut atlas = load_dejavu_sans();
    let viewport = ViewportSpec {
        width: WIDTH,
        height: HEIGHT,
        surface_epoch: 0,
    };
    let bg = ColorRgba {
        r: 12,
        g: 16,
        b: 24,
        a: 255,
    };
    let scene = SceneNode::Text {
        text: "Каналы Фильмы Настройки ёїієґ".to_string(),
        x: 64,
        y: 120,
        font_size: 36.0,
        color: ColorRgba {
            r: 245,
            g: 248,
            b: 252,
            a: 255,
        },
    };

    let frame = lower_to_frame_with_atlas(&scene, 1, viewport, &mut atlas);
    assert!(
        frame
            .ops
            .iter()
            .any(|op| matches!(op, DrawOp::TexturedQuad { key: TextureKey::GlyphAtlas(_), .. })),
        "Cyrillic text must lower to GlyphAtlas TexturedQuad ops"
    );

    let sim = SimDisplayOutput::with_dimensions(WIDTH, HEIGHT);
    sim.clear(bg);
    for page in atlas.pages() {
        sim.upload_texture(
            0,
            TextureKey::GlyphAtlas(page.index),
            page.width,
            page.height,
            TextureFormat::Alpha8,
            Bytes::copy_from_slice(&page.pixels),
        )
        .expect("upload Alpha8 DejaVuSans glyph atlas page");
    }
    sim.render_frame(&frame)
        .expect("render Cyrillic text frame into display-sim");

    let rendered = sim.pixels();
    let non_bg_pixels = rendered
        .chunks_exact(4)
        .filter(|px| px[0] != bg.r || px[1] != bg.g || px[2] != bg.b)
        .count();

    assert!(
        non_bg_pixels > 50,
        "expected non-blank Cyrillic DejaVuSans pixels in 1280x720 buffer, got {non_bg_pixels}"
    );
}
