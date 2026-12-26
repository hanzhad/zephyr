//! Acceptance tests for Wave 2 slice R4 (`display-sim` rendering and `DisplaySurfacePort`).

use contracts::common::{AssetId, AssetVariant, RectU32};
use contracts::display::{
    ColorRgba, DisplaySurfacePort, DrawOp, SurfaceError, TextureFormat, TextureKey, UiFrame,
    UvRect, ViewportSpec,
};
use display::{CompositorMode, DisplayOutput};
use display_sim::SimDisplayOutput;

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
const WHITE: ColorRgba = ColorRgba {
    r: 255,
    g: 255,
    b: 255,
    a: 255,
};

fn assert_surface_port<T: DisplaySurfacePort + DisplayOutput + Send + Sync>() {}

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

fn poster_key(id: &str) -> TextureKey {
    TextureKey::Asset {
        id: AssetId(id.to_string()),
        variant: AssetVariant::Poster,
    }
}

#[test]
fn sim_display_output_implements_display_surface_port_and_display_output() {
    assert_surface_port::<SimDisplayOutput>();

    let sim = SimDisplayOutput::with_dimensions(8, 8);
    assert_eq!(
        DisplaySurfacePort::viewport(&sim),
        ViewportSpec {
            width: 8,
            height: 8,
            surface_epoch: 0,
        }
    );

    let key = TextureKey::GlyphAtlas(0);
    assert_eq!(
        sim.upload_texture(
            0,
            key,
            2,
            2,
            TextureFormat::Alpha8,
            vec![255, 128, 64, 0].into(),
        ),
        Ok(())
    );

    let frame = make_frame(0, 8, 8, vec![]);
    assert_eq!(sim.submit_ui_frame(frame), Ok(()));
    assert_eq!(
        sim.present_frame(0, CompositorMode::UiOnly, &[], None),
        Ok(())
    );
    assert_eq!(sim.presented_frames(), 1);
}

#[test]
fn upload_texture_rejects_stale_epoch_and_mismatched_byte_length() {
    let sim = SimDisplayOutput::with_dimensions(8, 8);
    let vp = sim.handle_context_reset(3);
    assert_eq!(vp.surface_epoch, 3);

    let key = poster_key("bad-upload");
    assert_eq!(
        sim.upload_texture(2, key.clone(), 1, 1, TextureFormat::Alpha8, vec![255].into()),
        Err(SurfaceError::ContextReset { new_epoch: 3 })
    );

    let rgba_err =
        sim.upload_texture(3, key.clone(), 2, 2, TextureFormat::Rgba8, vec![0; 4].into());
    assert!(
        matches!(rgba_err, Err(SurfaceError::UploadFailed { .. })),
        "expected UploadFailed for short Rgba8 buffer, got {rgba_err:?}"
    );

    let alpha_err = sim.upload_texture(3, key, 2, 2, TextureFormat::Alpha8, vec![0; 2].into());
    assert!(
        matches!(alpha_err, Err(SurfaceError::UploadFailed { .. })),
        "expected UploadFailed for short Alpha8 buffer, got {alpha_err:?}"
    );
}

#[test]
fn textured_quad_alpha8_modulates_tint_alpha_with_src_over() {
    let sim = SimDisplayOutput::with_dimensions(4, 4);
    sim.clear(BLACK);

    let key = TextureKey::GlyphAtlas(7);
    let alpha_mask = vec![0u8, 128u8, 255u8, 64u8];
    assert_eq!(
        sim.upload_texture(0, key.clone(), 4, 1, TextureFormat::Alpha8, alpha_mask.into()),
        Ok(())
    );

    let frame = make_frame(
        0,
        4,
        4,
        vec![DrawOp::TexturedQuad {
            key,
            src_uv: UvRect {
                u0: 0.0,
                v0: 0.0,
                u1: 1.0,
                v1: 1.0,
            },
            dst: RectU32 {
                x: 0,
                y: 0,
                width: 4,
                height: 1,
            },
            tint: ColorRgba {
                r: 255,
                g: 0,
                b: 0,
                a: 200,
            },
        }],
    );

    assert_eq!(sim.submit_ui_frame(frame), Ok(()));

    let p0 = sim.pixel_at(0, 0).expect("pixel (0,0)");
    let p1 = sim.pixel_at(1, 0).expect("pixel (1,0)");
    let p2 = sim.pixel_at(2, 0).expect("pixel (2,0)");
    let p3 = sim.pixel_at(3, 0).expect("pixel (3,0)");

    assert_eq!(p0, BLACK, "alpha texel 0 must leave background unchanged");
    assert!(
        p0.r < p3.r && p3.r < p1.r && p1.r < p2.r,
        "expected distinct non-solid glyph mask pixels: p0={p0:?}, p3={p3:?}, p1={p1:?}, p2={p2:?}"
    );
    assert!(
        (95..=105).contains(&p1.r),
        "expected SRC_OVER red near 100 for alpha=128, tint.a=200; got {p1:?}"
    );
    assert!(
        (195..=205).contains(&p2.r),
        "expected SRC_OVER red near 200 for alpha=255, tint.a=200; got {p2:?}"
    );
    assert_eq!(p1.g, 0);
    assert_eq!(p2.g, 0);
    assert_eq!(p3.g, 0);
    assert_eq!(p1.a, 255);
    assert_eq!(p2.a, 255);
    assert_eq!(p3.a, 255);
    assert_eq!(sim.pixel_at(1, 1), Some(BLACK));
}

#[test]
fn textured_quad_rgba8_samples_src_uv_and_applies_tint() {
    let sim = SimDisplayOutput::with_dimensions(4, 4);
    sim.clear(BLACK);

    let key = poster_key("poster-uv");
    // 2x2 RGBA8: (0,0)=RED, (1,0)=GREEN, (0,1)=BLUE, (1,1)=WHITE
    let pixels: Vec<u8> = [
        255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
    ]
    .to_vec();
    assert_eq!(
        sim.upload_texture(0, key.clone(), 2, 2, TextureFormat::Rgba8, pixels.into()),
        Ok(())
    );

    let frame = make_frame(
        0,
        4,
        4,
        vec![
            DrawOp::TexturedQuad {
                key: key.clone(),
                src_uv: UvRect {
                    u0: 0.0,
                    v0: 0.0,
                    u1: 1.0,
                    v1: 1.0,
                },
                dst: RectU32 {
                    x: 0,
                    y: 0,
                    width: 2,
                    height: 2,
                },
                tint: WHITE,
            },
            DrawOp::TexturedQuad {
                key,
                src_uv: UvRect {
                    u0: 0.5,
                    v0: 0.0,
                    u1: 1.0,
                    v1: 0.5,
                },
                dst: RectU32 {
                    x: 2,
                    y: 2,
                    width: 2,
                    height: 2,
                },
                tint: ColorRgba {
                    r: 255,
                    g: 128,
                    b: 128,
                    a: 255,
                },
            },
        ],
    );

    assert_eq!(sim.submit_ui_frame(frame), Ok(()));

    assert_eq!(sim.pixel_at(0, 0), Some(RED));
    assert_eq!(sim.pixel_at(1, 0), Some(GREEN));
    assert_eq!(sim.pixel_at(0, 1), Some(BLUE));
    assert_eq!(sim.pixel_at(1, 1), Some(WHITE));

    let tinted = sim.pixel_at(2, 2).expect("tinted pixel (2,2)");
    assert_eq!(tinted.r, 0);
    assert_eq!(tinted.b, 0);
    assert!(
        (125..=131).contains(&tinted.g),
        "expected sub-UV GREEN * tint.g(128) ~= 128, got {tinted:?}"
    );
    assert_eq!(tinted.a, 255);
    assert_eq!(sim.pixel_at(0, 3), Some(BLACK));
}

#[test]
fn rect_with_radius_renders_sdf_rounded_corners_with_antialiasing() {
    let sim = SimDisplayOutput::with_dimensions(20, 20);
    sim.clear(BLACK);

    let frame = make_frame(
        0,
        20,
        20,
        vec![DrawOp::Rect {
            dst: RectU32 {
                x: 2,
                y: 2,
                width: 16,
                height: 16,
            },
            color: WHITE,
            radius: 6.0,
        }],
    );

    assert_eq!(sim.submit_ui_frame(frame), Ok(()));

    assert_eq!(sim.pixel_at(10, 10), Some(WHITE));

    let tl = sim.pixel_at(2, 2).expect("top-left corner");
    let tr = sim.pixel_at(17, 2).expect("top-right corner");
    let bl = sim.pixel_at(2, 17).expect("bottom-left corner");
    let br = sim.pixel_at(17, 17).expect("bottom-right corner");
    assert!(
        tl.r < 20,
        "rounded corner outer pixel (2,2) must be clipped outside radius, got {tl:?}"
    );
    assert_eq!(tl, tr, "top corners should be symmetric");
    assert_eq!(tl, bl, "left corners should be symmetric");
    assert_eq!(tl, br, "diagonal corners should be symmetric");

    let mut has_aa_pixel = false;
    for y in 2..=8 {
        for x in 2..=8 {
            let p = sim.pixel_at(x, y).expect("corner region pixel");
            if p.r > 0 && p.r < 255 {
                has_aa_pixel = true;
            }
        }
    }
    assert!(
        has_aa_pixel,
        "expected anti-aliased intermediate SDF pixels along rounded corner arc"
    );
}

#[test]
fn shadow_quad_renders_one_pass_gradient_falloff() {
    let sim = SimDisplayOutput::with_dimensions(24, 24);
    sim.clear(BLACK);

    let frame = make_frame(
        0,
        24,
        24,
        vec![DrawOp::ShadowQuad {
            dst: RectU32 {
                x: 4,
                y: 4,
                width: 16,
                height: 16,
            },
            color: ColorRgba {
                r: 255,
                g: 255,
                b: 255,
                a: 200,
            },
            spread: 4.0,
            radius: 4.0,
        }],
    );

    assert_eq!(sim.submit_ui_frame(frame), Ok(()));

    let center = sim.pixel_at(12, 12).expect("center pixel");
    let outer_corner = sim.pixel_at(4, 4).expect("outer corner pixel");
    assert!(
        center.r > outer_corner.r,
        "shadow should fall off from center to outer corner: center={center:?}, corner={outer_corner:?}"
    );
    assert!(
        outer_corner.r < 120,
        "outer corner of shadow should attenuate below flat alpha, got {outer_corner:?}"
    );
    assert_eq!(sim.pixel_at(0, 0), Some(BLACK));

    let mut distinct_levels = std::collections::BTreeSet::new();
    for y in 4..20 {
        for x in 4..20 {
            distinct_levels.insert(sim.pixel_at(x, y).expect("shadow pixel").r);
        }
    }
    assert!(
        distinct_levels.len() >= 3,
        "expected at least 3 distinct falloff levels in ShadowQuad, got {distinct_levels:?}"
    );
}

#[test]
fn context_reset_evicts_cached_textures_from_previous_epoch() {
    let sim = SimDisplayOutput::with_dimensions(4, 4);
    sim.clear(BLACK);

    let key = poster_key("epoch-evict");
    let green_tex: Vec<u8> = vec![0, 255, 0, 255];
    assert_eq!(
        sim.upload_texture(0, key.clone(), 1, 1, TextureFormat::Rgba8, green_tex.into()),
        Ok(())
    );

    let epoch0_frame = make_frame(
        0,
        4,
        4,
        vec![DrawOp::TexturedQuad {
            key: key.clone(),
            src_uv: UvRect {
                u0: 0.0,
                v0: 0.0,
                u1: 1.0,
                v1: 1.0,
            },
            dst: RectU32 {
                x: 0,
                y: 0,
                width: 2,
                height: 2,
            },
            tint: WHITE,
        }],
    );
    assert_eq!(sim.submit_ui_frame(epoch0_frame), Ok(()));
    assert_eq!(sim.pixel_at(0, 0), Some(GREEN));

    let new_vp = sim.handle_context_reset(1);
    assert_eq!(new_vp.surface_epoch, 1);
    sim.clear(BLACK);

    let epoch1_uncached = make_frame(
        1,
        4,
        4,
        vec![DrawOp::TexturedQuad {
            key: key.clone(),
            src_uv: UvRect {
                u0: 0.0,
                v0: 0.0,
                u1: 1.0,
                v1: 1.0,
            },
            dst: RectU32 {
                x: 0,
                y: 0,
                width: 2,
                height: 2,
            },
            tint: RED,
        }],
    );
    assert_eq!(sim.submit_ui_frame(epoch1_uncached), Ok(()));
    assert_ne!(
        sim.pixel_at(0, 0),
        Some(GREEN),
        "stale epoch-0 texture must be evicted on ContextReset"
    );

    let blue_tex: Vec<u8> = vec![0, 0, 255, 255];
    assert_eq!(
        sim.upload_texture(1, key.clone(), 1, 1, TextureFormat::Rgba8, blue_tex.into()),
        Ok(())
    );
    sim.clear(BLACK);
    let epoch1_reloaded = make_frame(
        1,
        4,
        4,
        vec![DrawOp::TexturedQuad {
            key,
            src_uv: UvRect {
                u0: 0.0,
                v0: 0.0,
                u1: 1.0,
                v1: 1.0,
            },
            dst: RectU32 {
                x: 0,
                y: 0,
                width: 2,
                height: 2,
            },
            tint: WHITE,
        }],
    );
    assert_eq!(sim.submit_ui_frame(epoch1_reloaded), Ok(()));
    assert_eq!(sim.pixel_at(0, 0), Some(BLUE));
}
