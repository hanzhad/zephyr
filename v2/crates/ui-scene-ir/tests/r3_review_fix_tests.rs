//! Regression tests for PR #126 auto-review fix in `ui-scene-ir`:
//! - `SceneNode::Text` with `font_size: 600.0` surfaces `FontError::GlyphTooLarge`.
//! - `layout_text_ops` advances `cursor_x` by the glyph's horizontal advance when
//!   rasterization fails so subsequent glyphs never shift left or collide.

use contracts::display::{ColorRgba, DrawOp, ViewportSpec};
use ui_scene_ir::{
    lower_to_frame_with_atlas_checked, FontAtlas, FontError, SceneNode,
};

const DEJAVU_SANS_PATH: &str = "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf";

fn load_dejavu_sans() -> Vec<u8> {
    std::fs::read(DEJAVU_SANS_PATH)
        .expect("DejaVuSans.ttf must be installed at /usr/share/fonts/truetype/dejavu/DejaVuSans.ttf")
}

fn white() -> ColorRgba {
    ColorRgba { r: 255, g: 255, b: 255, a: 255 }
}

fn quad_x_positions(ops: &[DrawOp]) -> Vec<u32> {
    ops.iter()
        .map(|op| match op {
            DrawOp::TexturedQuad { dst, .. } => dst.x,
            other => panic!("expected DrawOp::TexturedQuad, got {other:?}"),
        })
        .collect()
}

#[test]
fn oversized_text_node_surfaces_glyph_too_large_error() {
    let ttf = load_dejavu_sans();
    let mut atlas = FontAtlas::from_ttf_bytes(&ttf).expect("valid DejaVuSans.ttf bytes");
    let viewport = ViewportSpec {
        width: 1280,
        height: 720,
        surface_epoch: 1,
    };
    let scene = SceneNode::Text {
        text: "W".to_string(),
        x: 10,
        y: 20,
        font_size: 600.0,
        color: white(),
    };

    let err = lower_to_frame_with_atlas_checked(&scene, 1, viewport, &mut atlas)
        .expect_err("font_size 600.0 must surface FontError::GlyphTooLarge");
    assert!(
        matches!(err, FontError::GlyphTooLarge { ch: 'W', .. }),
        "expected GlyphTooLarge for 'W', got {err:?}"
    );
}

#[test]
fn layout_text_ops_checked_surfaces_glyph_too_large_error() {
    let ttf = load_dejavu_sans();
    let mut atlas = FontAtlas::from_ttf_bytes(&ttf).expect("valid DejaVuSans.ttf bytes");
    let mut ops = Vec::new();

    let err = atlas
        .layout_text_ops_checked("W", 0, 0, 600.0, white(), &mut ops)
        .expect_err("layout_text_ops_checked must surface GlyphTooLarge");
    assert!(
        matches!(err, FontError::GlyphTooLarge { ch: 'W', .. }),
        "expected GlyphTooLarge for 'W', got {err:?}"
    );
}

#[test]
fn layout_text_ops_preserves_pen_advance_after_oversized_glyph() {
    let ttf = load_dejavu_sans();
    let mut atlas = FontAtlas::from_ttf_bytes(&ttf).expect("valid DejaVuSans.ttf bytes");
    let font = fontdue::Font::from_bytes(ttf.as_slice(), fontdue::FontSettings::default())
        .expect("valid DejaVuSans.ttf bytes");

    // Find a (font_size, ch) pair where 'A' and 'B' fit in the 512x512 atlas page
    // while `ch` exceeds ATLAS_PAGE_SIZE - 2 * padding and fails with GlyphTooLarge.
    let candidates = ['\u{2014}', '\u{2588}', '\u{2026}', 'W', 'M', '@', '\u{2E3A}', '\u{2E3B}'];
    let mut chosen: Option<(f32, char)> = None;
    for px in [560.0_f32, 540.0, 520.0, 500.0, 480.0, 460.0, 440.0, 400.0, 360.0, 320.0] {
        let mut probe = FontAtlas::from_ttf_bytes(&ttf).expect("valid DejaVuSans.ttf bytes");
        if probe.rasterize_glyph('A', px).is_err() || probe.rasterize_glyph('B', px).is_err() {
            continue;
        }
        for ch in candidates {
            if !probe.has_char(ch) {
                continue;
            }
            if matches!(probe.rasterize_glyph(ch, px), Err(FontError::GlyphTooLarge { .. })) {
                chosen = Some((px, ch));
                break;
            }
        }
        if chosen.is_some() {
            break;
        }
    }
    let (px, oversized) = chosen.expect(
        "expected at least one DejaVuSans glyph to exceed 510px while 'A' and 'B' still fit",
    );

    let start_x = 10u32;
    let mut ops_ab = Vec::new();
    atlas.layout_text_ops("AB", start_x, 20, px, white(), &mut ops_ab);
    let xs_ab = quad_x_positions(&ops_ab);
    assert_eq!(xs_ab.len(), 2, "expected quads for 'A' and 'B'");

    let text_with_oversized = format!("A{oversized}B");
    let mut ops_with_oversized = Vec::new();
    atlas.layout_text_ops(&text_with_oversized, start_x, 20, px, white(), &mut ops_with_oversized);
    let xs_with_oversized = quad_x_positions(&ops_with_oversized);
    assert_eq!(
        xs_with_oversized.len(),
        2,
        "oversized glyph {oversized:?} should be omitted while 'A' and 'B' still emit quads"
    );

    let a_metrics = font.metrics('A', px.max(1.0).round());
    let oversized_metrics = font.metrics(oversized, px.max(1.0).round());
    let b_metrics = font.metrics('B', px.max(1.0).round());
    let expected_b_x = (start_x as f32 + a_metrics.advance_width + oversized_metrics.advance_width
        + b_metrics.xmin as f32)
        .round()
        .max(0.0) as u32;

    assert_eq!(xs_with_oversized[0], xs_ab[0], "'A' position must be unchanged");
    assert_eq!(
        xs_with_oversized[1], expected_b_x,
        "'B' must preserve pen advance after failed glyph {oversized:?} at {px}px"
    );
    assert!(
        xs_with_oversized[1] > xs_ab[1],
        "'B' shifted left after oversized glyph: got {} vs 'AB' {}",
        xs_with_oversized[1],
        xs_ab[1]
    );
}
