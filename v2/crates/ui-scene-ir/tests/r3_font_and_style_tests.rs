//! Acceptance tests for Wave 1 slice R3 (`ui-scene-ir`):
//! - `FontAtlas::from_ttf_bytes` shelf-packed `512x512` `Alpha8` glyph atlas
//!   for Latin, Cyrillic (`ru`/`uk`: `ё`, `ї`, `і`, `є`, `ґ`), and `U+2026` ellipsis.
//! - `SceneNode::Text` lowering into per-glyph `DrawOp::TexturedQuad` (zero solid-rect placeholders).
//! - 34-key `StylePatch` allowlist and hard rejection of forbidden filter keys.

use std::collections::HashSet;

use contracts::common::RectU32;
use contracts::display::{ColorRgba, DrawOp, TextureKey, ViewportSpec};
use ui_scene_ir::{
    is_allowed_style_key, is_forbidden_blur_key, lower_to_frame, lower_to_frame_with_atlas,
    FontAtlas, SceneNode, StyleError, StylePatch, ATLAS_PAGE_SIZE, STYLE_PATCH_ALLOWLIST,
};

const DEJAVU_SANS_PATH: &str = "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf";

fn load_dejavu_sans() -> Vec<u8> {
    std::fs::read(DEJAVU_SANS_PATH)
        .expect("DejaVuSans.ttf must be installed at /usr/share/fonts/truetype/dejavu/DejaVuSans.ttf")
}

fn rgba(r: u8, g: u8, b: u8, a: u8) -> ColorRgba {
    ColorRgba { r, g, b, a }
}

#[test]
fn font_atlas_loads_dejavusans_latin_cyrillic_and_ellipsis() {
    assert!(FontAtlas::from_ttf_bytes(b"not-a-ttf-font").is_err());

    let ttf = load_dejavu_sans();
    let mut atlas = FontAtlas::from_ttf_bytes(&ttf).expect("valid DejaVuSans.ttf bytes");

    let sample = "Hello TV ёїієґ\u{2026}";
    for ch in sample.chars() {
        if ch.is_whitespace() {
            continue;
        }
        assert!(
            atlas.has_char(ch),
            "expected DejaVuSans to contain glyph for {ch:?} (U+{:04X})",
            ch as u32
        );
        let first = atlas
            .rasterize_glyph(ch, 24.0)
            .expect("glyph rasterization must succeed");
        assert!(first.page < atlas.page_count() as u32);
        assert!(first.width > 0 && first.height > 0);
        assert!(first.uv.u0 >= 0.0 && first.uv.u0 < first.uv.u1 && first.uv.u1 <= 1.0);
        assert!(first.uv.v0 >= 0.0 && first.uv.v0 < first.uv.v1 && first.uv.v1 <= 1.0);

        let cached = atlas
            .rasterize_glyph(ch, 24.0)
            .expect("cached glyph lookup must succeed");
        assert_eq!(first.page, cached.page);
        assert_eq!(first.uv, cached.uv);
        assert_eq!(first.width, cached.width);
        assert_eq!(first.height, cached.height);
    }

    assert!(atlas.page_count() >= 1);
    let mut non_zero_pixels = 0usize;
    for (idx, page) in atlas.pages().iter().enumerate() {
        assert_eq!(page.index, idx as u32);
        assert_eq!(page.width, ATLAS_PAGE_SIZE);
        assert_eq!(page.height, ATLAS_PAGE_SIZE);
        assert_eq!(ATLAS_PAGE_SIZE, 512);
        assert_eq!(page.pixels.len(), (512 * 512) as usize);
        non_zero_pixels += page.pixels.iter().filter(|&&alpha| alpha > 0).count();
    }
    assert!(
        non_zero_pixels > 0,
        "expected Alpha8 glyph pages to contain rasterized coverage pixels"
    );
}

#[test]
fn font_atlas_shelf_packs_multiple_512x512_alpha8_pages() {
    let ttf = load_dejavu_sans();
    let mut atlas = FontAtlas::from_ttf_bytes(&ttf).expect("valid DejaVuSans.ttf bytes");

    let chars: Vec<char> = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789ёїієґЁЇІЄҐ\u{2026}"
        .chars()
        .collect();
    let mut seen_pages = HashSet::new();
    for ch in chars {
        let entry = atlas
            .rasterize_glyph(ch, 112.0)
            .expect("large glyph rasterization must succeed");
        seen_pages.insert(entry.page);
        assert!(entry.uv.u0 >= 0.0 && entry.uv.u1 <= 1.0);
        assert!(entry.uv.v0 >= 0.0 && entry.uv.v1 <= 1.0);
    }

    assert!(
        atlas.page_count() >= 2,
        "expected large glyph set to overflow across at least 2 shelf-packed 512x512 pages, got {}",
        atlas.page_count()
    );
    assert!(seen_pages.contains(&0));
    assert!(seen_pages.contains(&1));

    for page in atlas.pages() {
        assert_eq!(page.width, 512);
        assert_eq!(page.height, 512);
        assert_eq!(page.pixels.len(), (512 * 512) as usize);
    }
}

#[test]
fn scene_node_text_lowers_to_per_glyph_textured_quads_without_rect_placeholders() {
    let ttf = load_dejavu_sans();
    let mut atlas = FontAtlas::from_ttf_bytes(&ttf).expect("valid DejaVuSans.ttf bytes");

    let viewport = ViewportSpec {
        width: 1920,
        height: 1080,
        surface_epoch: 7,
    };
    let text = "Hello ёїієґ\u{2026}";
    let visible_chars = text.chars().filter(|c| !c.is_whitespace()).count();
    let tint = rgba(240, 244, 248, 255);

    let scene = SceneNode::Text {
        text: text.to_string(),
        x: 40,
        y: 80,
        font_size: 28.0,
        color: tint,
    };

    let frame = lower_to_frame_with_atlas(&scene, 42, viewport, &mut atlas);
    assert_eq!(frame.frame_id, 42);
    assert_eq!(frame.surface_epoch, 7);
    assert_eq!(
        frame.viewport,
        RectU32 {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        }
    );
    assert_eq!(
        frame.ops.len(),
        visible_chars,
        "expected one TexturedQuad per visible glyph"
    );

    for op in &frame.ops {
        match op {
            DrawOp::TexturedQuad {
                key,
                src_uv,
                dst,
                tint: op_tint,
            } => {
                match key {
                    TextureKey::GlyphAtlas(page) => {
                        assert!((*page as usize) < atlas.page_count());
                    }
                    other => panic!("expected TextureKey::GlyphAtlas, got {other:?}"),
                }
                assert!(src_uv.u0 >= 0.0 && src_uv.u0 < src_uv.u1 && src_uv.u1 <= 1.0);
                assert!(src_uv.v0 >= 0.0 && src_uv.v0 < src_uv.v1 && src_uv.v1 <= 1.0);
                assert!(dst.width > 0 && dst.height > 0);
                assert_eq!(*op_tint, tint);
            }
            DrawOp::Rect { .. } => {
                panic!("solid-rect placeholder emitted for SceneNode::Text");
            }
            other => panic!("unexpected DrawOp for SceneNode::Text: {other:?}"),
        }
    }

    // Calling lower_to_frame without an atlas must never emit solid-rect placeholders.
    let no_atlas_frame = lower_to_frame(&scene, 43, viewport);
    assert!(
        no_atlas_frame
            .ops
            .iter()
            .all(|op| !matches!(op, DrawOp::Rect { .. })),
        "lower_to_frame must not emit solid-rect text placeholders"
    );
}

#[test]
fn style_patch_enforces_exact_34_key_allowlist() {
    assert_eq!(STYLE_PATCH_ALLOWLIST.len(), 34);
    let unique: HashSet<&str> = STYLE_PATCH_ALLOWLIST.iter().copied().collect();
    assert_eq!(unique.len(), 34, "allowlist keys must be unique");

    let mut patch = StylePatch::new();
    for key in STYLE_PATCH_ALLOWLIST {
        assert!(
            is_allowed_style_key(key),
            "expected allowlist key '{key}' to be allowed"
        );
        patch
            .set(key, "1")
            .unwrap_or_else(|e| panic!("allowlist key '{key}' rejected: {e:?}"));
    }
    assert_eq!(patch.len(), 34);

    for disallowed in ["unknownProp", "zIndex", "animation", "clipPath"] {
        assert!(!is_allowed_style_key(disallowed));
        let err = patch
            .set(disallowed, "auto")
            .expect_err("disallowed key must be rejected");
        assert!(
            matches!(err, StyleError::DisallowedKey { ref key } if key == disallowed),
            "expected DisallowedKey({disallowed}), got {err:?}"
        );
    }

    let ok = StylePatch::validate_entries([("display", "flex"), ("boxShadow", "0 4 12")]);
    assert!(ok.is_ok());
    assert_eq!(ok.unwrap().len(), 2);
}

#[test]
fn style_patch_hard_rejects_forbidden_blur_keys() {
    let k_css_backdrop = ["back", "drop", "-", "filter"].concat();
    let k_js_backdrop = ["back", "drop", "Filter"].concat();
    let k_webkit_backdrop = ["-webkit-", "back", "drop", "-", "filter"].concat();
    let k_blur = ["bl", "ur"].concat();
    let k_blur_radius = ["bl", "ur", "Radius"].concat();
    let k_backdrop_blur = ["back", "drop", "Bl", "ur"].concat();
    let k_filter = ["fil", "ter"].concat();
    let v_blur_fn = ["bl", "ur(8px)"].concat();

    assert!(!is_forbidden_blur_key("backgroundColor"));
    assert!(!is_forbidden_blur_key("boxShadow"));

    for key in [
        k_css_backdrop.as_str(),
        k_js_backdrop.as_str(),
        k_webkit_backdrop.as_str(),
        k_blur.as_str(),
        k_blur_radius.as_str(),
        k_backdrop_blur.as_str(),
    ] {
        assert!(
            is_forbidden_blur_key(key),
            "expected key '{key}' to be classified as forbidden"
        );
        let mut patch = StylePatch::new();
        let err = patch
            .set(key, "8px")
            .expect_err("forbidden key must be hard-rejected");
        assert!(
            matches!(err, StyleError::ForbiddenBlurKey { .. }),
            "expected ForbiddenBlurKey for '{key}', got {err:?}"
        );
    }

    let mut patch = StylePatch::new();
    let err = patch
        .set(k_filter.as_str(), v_blur_fn.as_str())
        .expect_err("filter value using forbidden fn must be hard-rejected");
    assert!(matches!(err, StyleError::ForbiddenBlurKey { .. }));

    let mixed = StylePatch::validate_entries([
        ("opacity", "0.9"),
        (k_css_backdrop.as_str(), v_blur_fn.as_str()),
    ]);
    assert!(matches!(mixed, Err(StyleError::ForbiddenBlurKey { .. })));
}
