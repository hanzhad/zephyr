//! Failing acceptance tests for Wave 2 slice R5b (`ui-screen-tv`):
//!
//! - All 6 canonical screens (`Home`, `Channels`, `Movies`, `Detail`,
//!   `Settings`, `PlayerOsd`) build valid, deterministic, contract-compliant
//!   `UiFrame`s lowered via `ui-scene-ir`.
//! - `TvScreen::Settings` emits strictly 2 non-overlapping top-level `PushClip`
//!   panes: left Categories rail (~33% width) and right Options detail (~67%).
//! - `TvScreen::PlayerOsd` emits zero corner clock glyph quads in the top-right
//!   quadrant (`dst.x >= 3 * width / 4 && dst.y < height / 8`).
//! - `TvScreenHost::with_font_atlas` + `render_screen` emits real
//!   `DrawOp::TexturedQuad` glyph ops backed by `Alpha8` `DejaVuSans` atlas
//!   uploads and `Rgba8` poster blits via non-blocking `AssetPixelReadPort`,
//!   emitting a dark placeholder `DrawOp::Rect` on `Ok(None)` cache miss.
//! - `SurfaceError::ContextReset { new_epoch }` triggers full texture re-upload
//!   (`Alpha8` glyph atlas + `Rgba8` posters) and frame resubmission at
//!   `new_epoch`.
//!
//! # Expected Public API Additions (`ui_screen_tv`)
//!
//! ```rust
//! #[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
//! pub enum TvScreen {
//!     Home,
//!     Channels,
//!     Movies,
//!     Detail,
//!     Settings,
//!     PlayerOsd,
//!     // ... existing variants may remain for backward compatibility
//! }
//!
//! impl TvScreenHost {
//!     pub fn with_font_atlas(viewport: ViewportSpec, atlas: FontAtlas) -> Self;
//!     pub fn render_screen(
//!         &mut self,
//!         screen: TvScreen,
//!         frame_id: u64,
//!         pixels: &dyn AssetPixelReadPort,
//!         surface: &dyn DisplaySurfacePort,
//!     ) -> Result<UiFrame, SurfaceError>;
//! }
//! ```

use std::collections::HashMap;
use std::sync::Mutex;

use bytes::Bytes;
use contracts::common::{AssetId, AssetVariant, RectU32};
use contracts::data::{AssetPixelReadPort, DataError, DecodedRgba};
use contracts::display::{
    DisplaySurfacePort, DrawOp, SurfaceError, TextureFormat, TextureKey, UiFrame, ViewportSpec,
};
use ct_screen_os_assets::verify_uiframe_contract;
use ui_scene_ir::{lower_to_frame, FontAtlas};
use ui_screen_tv::{TvScreen, TvScreenHost};

const DEJAVU_SANS_PATH: &str = "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf";

const CANONICAL_SCREENS: [TvScreen; 6] = [
    TvScreen::Home,
    TvScreen::Channels,
    TvScreen::Movies,
    TvScreen::Detail,
    TvScreen::Settings,
    TvScreen::PlayerOsd,
];

fn load_dejavu_sans() -> FontAtlas {
    let bytes = std::fs::read(DEJAVU_SANS_PATH)
        .expect("DejaVuSans.ttf must be installed at /usr/share/fonts/truetype/dejavu/DejaVuSans.ttf");
    FontAtlas::from_ttf_bytes(&bytes).expect("valid DejaVuSans.ttf font bytes")
}

#[derive(Clone, Debug)]
struct UploadRecord {
    epoch: u64,
    key: TextureKey,
    width: u32,
    height: u32,
    format: TextureFormat,
    len: usize,
}

struct RecordingSurface {
    viewport: Mutex<ViewportSpec>,
    uploads: Mutex<Vec<UploadRecord>>,
    frames: Mutex<Vec<UiFrame>>,
    inject_reset_epoch: Mutex<Option<u64>>,
}

impl RecordingSurface {
    fn new(viewport: ViewportSpec) -> Self {
        Self {
            viewport: Mutex::new(viewport),
            uploads: Mutex::new(Vec::new()),
            frames: Mutex::new(Vec::new()),
            inject_reset_epoch: Mutex::new(None),
        }
    }

    fn trigger_next_reset(&self, new_epoch: u64) {
        *self.inject_reset_epoch.lock().unwrap() = Some(new_epoch);
    }

    fn uploads(&self) -> Vec<UploadRecord> {
        self.uploads.lock().unwrap().clone()
    }

    fn frames(&self) -> Vec<UiFrame> {
        self.frames.lock().unwrap().clone()
    }
}

impl DisplaySurfacePort for RecordingSurface {
    fn viewport(&self) -> ViewportSpec {
        *self.viewport.lock().unwrap()
    }

    fn upload_texture(
        &self,
        epoch: u64,
        key: TextureKey,
        width: u32,
        height: u32,
        format: TextureFormat,
        bytes: Bytes,
    ) -> Result<(), SurfaceError> {
        let current_epoch = self.viewport.lock().unwrap().surface_epoch;
        if epoch != current_epoch {
            return Err(SurfaceError::ContextReset {
                new_epoch: current_epoch,
            });
        }
        self.uploads.lock().unwrap().push(UploadRecord {
            epoch,
            key,
            width,
            height,
            format,
            len: bytes.len(),
        });
        Ok(())
    }

    fn submit_ui_frame(&self, frame: UiFrame) -> Result<(), SurfaceError> {
        if let Some(new_epoch) = self.inject_reset_epoch.lock().unwrap().take() {
            self.viewport.lock().unwrap().surface_epoch = new_epoch;
            return Err(SurfaceError::ContextReset { new_epoch });
        }
        let current_epoch = self.viewport.lock().unwrap().surface_epoch;
        if frame.surface_epoch != current_epoch {
            return Err(SurfaceError::ContextReset {
                new_epoch: current_epoch,
            });
        }
        self.frames.lock().unwrap().push(frame);
        Ok(())
    }
}

struct FakePixelPort {
    assets: HashMap<(AssetId, AssetVariant), DecodedRgba>,
    default_rgba: Option<DecodedRgba>,
    calls: Mutex<usize>,
}

impl FakePixelPort {
    fn empty() -> Self {
        Self {
            assets: HashMap::new(),
            default_rgba: None,
            calls: Mutex::new(0),
        }
    }

    fn with_default_poster(w: u32, h: u32) -> Self {
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        for chunk in pixels.chunks_exact_mut(4) {
            chunk[0] = 44;
            chunk[1] = 112;
            chunk[2] = 200;
            chunk[3] = 255;
        }
        Self {
            assets: HashMap::new(),
            default_rgba: Some(DecodedRgba {
                width: w,
                height: h,
                pixels: Bytes::from(pixels),
            }),
            calls: Mutex::new(0),
        }
    }

    fn call_count(&self) -> usize {
        *self.calls.lock().unwrap()
    }
}

impl AssetPixelReadPort for FakePixelPort {
    fn read_decoded_rgba(
        &self,
        id: &AssetId,
        variant: AssetVariant,
    ) -> Result<Option<DecodedRgba>, DataError> {
        *self.calls.lock().unwrap() += 1;
        if let Some(hit) = self.assets.get(&(id.clone(), variant)) {
            return Ok(Some(hit.clone()));
        }
        Ok(self.default_rgba.clone())
    }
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
            _ => {}
        }
    }
    assert_eq!(depth, 0, "unclosed PushClip op(s): depth={depth}");
}

fn top_level_clips(ops: &[DrawOp]) -> Vec<RectU32> {
    let mut depth: usize = 0;
    let mut clips = Vec::new();
    for op in ops {
        match op {
            DrawOp::PushClip { rect } => {
                if depth == 0 {
                    clips.push(*rect);
                }
                depth += 1;
            }
            DrawOp::PopClip => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    clips
}

#[test]
fn all_six_canonical_screens_build_distinct_contract_frames() {
    let viewport = ViewportSpec {
        width: 1920,
        height: 1080,
        surface_epoch: 1,
    };
    let host = TvScreenHost::new(viewport);
    let surface = RecordingSurface::new(viewport);

    let mut frames = Vec::new();
    for (idx, screen) in CANONICAL_SCREENS.iter().copied().enumerate() {
        let frame_id = (idx as u64) + 1;
        let scene = host.build_scene(screen);
        let lowered = lower_to_frame(&scene, frame_id, viewport);
        let frame = host.build_frame(screen, frame_id);

        assert_eq!(frame, lowered, "{screen:?} must lower via ui_scene_ir");
        assert_eq!(frame.frame_id, frame_id);
        assert_eq!(frame.surface_epoch, viewport.surface_epoch);
        assert_balanced_clips(&frame.ops);
        assert!(
            verify_uiframe_contract(&surface, &frame).is_ok(),
            "contract check failed for {screen:?}"
        );
        frames.push(frame);
    }

    for i in 0..frames.len() {
        for j in (i + 1)..frames.len() {
            assert_ne!(
                frames[i].ops, frames[j].ops,
                "{:?} and {:?} must produce distinct op streams",
                CANONICAL_SCREENS[i], CANONICAL_SCREENS[j]
            );
        }
    }
}

#[test]
fn settings_renders_two_non_overlapping_panes_at_33_and_67_percent() {
    let viewport = ViewportSpec {
        width: 1920,
        height: 1080,
        surface_epoch: 2,
    };
    let host = TvScreenHost::new(viewport);
    let frame = host.build_frame(TvScreen::Settings, 10);

    assert_balanced_clips(&frame.ops);
    let panes = top_level_clips(&frame.ops);
    assert_eq!(
        panes.len(),
        2,
        "Settings must render strictly 2 top-level PushClip panes, got {panes:?}"
    );

    let (left, right) = (panes[0], panes[1]);
    assert!(
        !rects_overlap(left, right),
        "Settings panes must not overlap: left={left:?}, right={right:?}"
    );
    assert_eq!(left.x, 0, "left Categories rail must start at x=0");
    assert!(
        left.x < right.x,
        "left rail must precede right Options detail pane"
    );

    let left_pct = (left.width as f64 / viewport.width as f64) * 100.0;
    let right_pct = (right.width as f64 / viewport.width as f64) * 100.0;
    assert!(
        (30.0..=36.0).contains(&left_pct),
        "left Categories rail width must be ~33%, got {left_pct:.1}% ({}px)",
        left.width
    );
    assert!(
        (64.0..=70.0).contains(&right_pct),
        "right Options detail width must be ~67%, got {right_pct:.1}% ({}px)",
        right.width
    );
}

#[test]
fn player_osd_has_zero_corner_clock_in_top_right_quadrant() {
    let viewport = ViewportSpec {
        width: 1920,
        height: 1080,
        surface_epoch: 3,
    };
    let mut host = TvScreenHost::with_font_atlas(viewport, load_dejavu_sans());
    let pixels = FakePixelPort::empty();
    let surface = RecordingSurface::new(viewport);

    let frame = host
        .render_screen(TvScreen::PlayerOsd, 20, &pixels, &surface)
        .expect("PlayerOsd render must succeed");

    assert_balanced_clips(&frame.ops);
    let corner_x = 3 * viewport.width / 4;
    let corner_y_limit = viewport.height / 8;

    let glyph_count = frame
        .ops
        .iter()
        .filter(|op| {
            matches!(
                op,
                DrawOp::TexturedQuad {
                    key: TextureKey::GlyphAtlas(_),
                    ..
                }
            )
        })
        .count();
    assert!(
        glyph_count > 0,
        "PlayerOsd must emit real GlyphAtlas TexturedQuad ops via DejaVuSans"
    );

    for (idx, op) in frame.ops.iter().enumerate() {
        if let DrawOp::TexturedQuad {
            key: TextureKey::GlyphAtlas(_),
            dst,
            ..
        } = op
        {
            assert!(
                !(dst.x >= corner_x && dst.y < corner_y_limit),
                "PlayerOsd op[{idx}] emits glyph {dst:?} inside top-right clock zone (x >= {corner_x}, y < {corner_y_limit})"
            );
        }
    }
}

#[test]
fn render_screen_uploads_dejavusans_alpha8_and_rgba8_posters_via_pixel_port() {
    let viewport = ViewportSpec {
        width: 1920,
        height: 1080,
        surface_epoch: 5,
    };
    let mut host = TvScreenHost::with_font_atlas(viewport, load_dejavu_sans());
    let pixels = FakePixelPort::with_default_poster(64, 96);
    let surface = RecordingSurface::new(viewport);

    let frame = host
        .render_screen(TvScreen::Home, 1, &pixels, &surface)
        .expect("Home render must succeed");

    assert!(
        pixels.call_count() > 0,
        "render_screen must query AssetPixelReadPort for posters"
    );

    let uploads = surface.uploads();
    let alpha_uploads: Vec<_> = uploads
        .iter()
        .filter(|u| matches!(u.key, TextureKey::GlyphAtlas(_)))
        .collect();
    let rgba_uploads: Vec<_> = uploads
        .iter()
        .filter(|u| matches!(u.key, TextureKey::Asset { .. }))
        .collect();

    assert!(
        !alpha_uploads.is_empty(),
        "must upload at least one GlyphAtlas page"
    );
    assert!(
        alpha_uploads
            .iter()
            .all(|u| u.format == TextureFormat::Alpha8 && u.len > 0),
        "GlyphAtlas uploads must use TextureFormat::Alpha8"
    );

    assert!(
        !rgba_uploads.is_empty(),
        "must upload at least one poster texture on AssetPixelReadPort hit"
    );
    assert!(
        rgba_uploads
            .iter()
            .all(|u| u.format == TextureFormat::Rgba8 && u.len == (u.width * u.height * 4) as usize),
        "poster uploads must use TextureFormat::Rgba8 with width*height*4 bytes"
    );

    let has_glyph_quad = frame.ops.iter().any(|op| {
        matches!(
            op,
            DrawOp::TexturedQuad {
                key: TextureKey::GlyphAtlas(_),
                ..
            }
        )
    });
    let has_asset_quad = frame.ops.iter().any(|op| {
        matches!(
            op,
            DrawOp::TexturedQuad {
                key: TextureKey::Asset { .. },
                ..
            }
        )
    });
    assert!(has_glyph_quad, "Home frame must emit GlyphAtlas TexturedQuad ops");
    assert!(has_asset_quad, "Home frame must emit Asset TexturedQuad poster blits");
}

#[test]
fn render_screen_emits_dark_placeholder_rect_on_asset_pixel_miss() {
    let viewport = ViewportSpec {
        width: 1920,
        height: 1080,
        surface_epoch: 6,
    };
    let mut host = TvScreenHost::with_font_atlas(viewport, load_dejavu_sans());
    let pixels = FakePixelPort::empty();
    let surface = RecordingSurface::new(viewport);

    let frame = host
        .render_screen(TvScreen::Movies, 1, &pixels, &surface)
        .expect("Movies render must succeed on Ok(None) pixel miss");

    assert!(
        pixels.call_count() > 0,
        "Movies render must query AssetPixelReadPort"
    );

    let uploads = surface.uploads();
    assert!(
        uploads
            .iter()
            .all(|u| !matches!(u.key, TextureKey::Asset { .. })),
        "must not upload bogus asset textures when AssetPixelReadPort returns Ok(None)"
    );

    let has_asset_quad = frame.ops.iter().any(|op| {
        matches!(
            op,
            DrawOp::TexturedQuad {
                key: TextureKey::Asset { .. },
                ..
            }
        )
    });
    assert!(
        !has_asset_quad,
        "Movies frame must replace missing posters instead of emitting dangling Asset quads"
    );

    let has_dark_placeholder = frame.ops.iter().any(|op| {
        matches!(
            op,
            DrawOp::Rect { color, dst, .. }
                if dst.width >= 40
                    && dst.height >= 40
                    && color.r < 64
                    && color.g < 64
                    && color.b < 64
                    && color.a == 255
        )
    });
    assert!(
        has_dark_placeholder,
        "Movies frame must emit a dark placeholder Rect on Ok(None) cache miss"
    );
}

#[test]
fn context_reset_triggers_full_texture_reupload_at_new_epoch() {
    let viewport = ViewportSpec {
        width: 1920,
        height: 1080,
        surface_epoch: 10,
    };
    let mut host = TvScreenHost::with_font_atlas(viewport, load_dejavu_sans());
    let pixels = FakePixelPort::with_default_poster(64, 96);
    let surface = RecordingSurface::new(viewport);

    let first = host
        .render_screen(TvScreen::Home, 1, &pixels, &surface)
        .expect("initial render at epoch 10 must succeed");
    assert_eq!(first.surface_epoch, 10);

    let initial_uploads = surface.uploads();
    assert!(
        initial_uploads.iter().any(|u| u.epoch == 10 && u.format == TextureFormat::Alpha8),
        "initial render must upload Alpha8 glyph atlas at epoch 10"
    );
    assert!(
        initial_uploads.iter().any(|u| u.epoch == 10 && u.format == TextureFormat::Rgba8),
        "initial render must upload Rgba8 posters at epoch 10"
    );

    surface.trigger_next_reset(11);
    let recovered = host
        .render_screen(TvScreen::Home, 2, &pixels, &surface)
        .expect("render must recover cleanly from SurfaceError::ContextReset");
    assert_eq!(recovered.surface_epoch, 11);

    let after_uploads = surface.uploads();
    assert!(
        after_uploads.iter().any(|u| u.epoch == 11 && u.format == TextureFormat::Alpha8),
        "ContextReset must trigger Alpha8 glyph atlas re-upload at epoch 11"
    );
    assert!(
        after_uploads.iter().any(|u| u.epoch == 11 && u.format == TextureFormat::Rgba8),
        "ContextReset must trigger Rgba8 poster re-upload at epoch 11"
    );
    assert!(
        surface.frames().iter().any(|f| f.surface_epoch == 11),
        "recovered frame must be submitted at new epoch 11"
    );
}