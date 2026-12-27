//! Failing `[test-writer]` integration tests for KA-8b:
//! Wire `FontAtlas` loading, `SqliteCatalogStore` content (`sweettv` live/vod),
//! and `TvScreenHost::render_screen` into `LiveState`.

use std::path::Path;
use std::sync::{Arc, Mutex};

use app::{
    build_screen_content, load_tv_screen_host, LiveState, NoopLiveMediaPort, DEFAULT_FONT_PATH,
};
use bytes::Bytes;
use catalog_sqlite::SqliteCatalogStore;
use contracts::common::RectU32;
use contracts::data::{AssetPixelReadPort, CatalogIngestPort, DataError, DecodedRgba, FreshnessMeta};
use contracts::display::{
    ColorRgba, DisplaySurfacePort, DrawOp, SurfaceError, TextureFormat, TextureKey, UiFrame,
    ViewportSpec,
};
use contracts::provider::{DrmScheme, MediaItem, MediaKind, ProviderId};
use ui_screen_tv::TvScreen;

/// Canonical `#38BDF8` accent color used for the focus border in `ui-screen-tv`.
const FOCUS_ACCENT: ColorRgba = ColorRgba {
    r: 56,
    g: 189,
    b: 248,
    a: 255,
};

struct NoopAssets;

impl AssetPixelReadPort for NoopAssets {
    fn read_decoded_rgba(
        &self,
        _id: &contracts::common::AssetId,
        _variant: contracts::common::AssetVariant,
    ) -> Result<Option<DecodedRgba>, DataError> {
        Ok(None)
    }
}

#[derive(Clone)]
struct UploadedTexture {
    key: TextureKey,
    format: TextureFormat,
    width: u32,
    height: u32,
    bytes: Bytes,
}

#[derive(Default)]
struct RecordingSurfaceState {
    uploads: Vec<UploadedTexture>,
    frames: Vec<UiFrame>,
    viewport: Option<ViewportSpec>,
}

struct RecordingSurface {
    state: Mutex<RecordingSurfaceState>,
}

impl RecordingSurface {
    fn new(width: u32, height: u32) -> Self {
        Self {
            state: Mutex::new(RecordingSurfaceState {
                uploads: Vec::new(),
                frames: Vec::new(),
                viewport: Some(ViewportSpec {
                    width,
                    height,
                    surface_epoch: 0,
                }),
            }),
        }
    }

    fn alpha8_glyph_uploads(&self) -> Vec<UploadedTexture> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .uploads
            .iter()
            .filter(|u| {
                matches!(u.key, TextureKey::GlyphAtlas(_)) && u.format == TextureFormat::Alpha8
            })
            .cloned()
            .collect()
    }

    fn last_frame(&self) -> Option<UiFrame> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.frames.last().cloned()
    }
}

impl DisplaySurfacePort for RecordingSurface {
    fn viewport(&self) -> ViewportSpec {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.viewport.unwrap_or(ViewportSpec {
            width: 1280,
            height: 720,
            surface_epoch: 0,
        })
    }

    fn upload_texture(
        &self,
        _epoch: u64,
        key: TextureKey,
        w: u32,
        h: u32,
        fmt: TextureFormat,
        bytes: Bytes,
    ) -> Result<(), SurfaceError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.uploads.push(UploadedTexture {
            key,
            format: fmt,
            width: w,
            height: h,
            bytes,
        });
        Ok(())
    }

    fn submit_ui_frame(&self, frame: UiFrame) -> Result<(), SurfaceError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.frames.push(frame);
        Ok(())
    }
}

fn make_item(provider: &str, id: &str, kind: MediaKind, title: &str, category: &str) -> MediaItem {
    MediaItem {
        id: id.to_owned(),
        provider: ProviderId(provider.to_owned()),
        kind,
        title: title.to_owned(),
        category: Some(category.to_owned()),
        poster_asset: None,
        duration_sec: None,
        drm_scheme: DrmScheme::None,
    }
}

fn freshness() -> FreshnessMeta {
    FreshnessMeta {
        fetched_at_epoch_sec: 1_700_000_000,
        ttl_sec: 3_600,
        etag: Some("ka8b-test".to_owned()),
    }
}

fn seeded_catalog() -> Arc<SqliteCatalogStore> {
    let store = SqliteCatalogStore::open_in_memory().expect("open in-memory catalog");
    let sweettv = ProviderId("sweettv".to_owned());
    let live_items = vec![
        make_item(
            "sweettv",
            "live-1",
            MediaKind::LiveChannel,
            "\u{041f}\u{0435}\u{0440}\u{0448}\u{0438}\u{0439} HD",
            "\u{041d}\u{043e}\u{0432}\u{0438}\u{043d}\u{0438}",
        ),
        make_item(
            "sweettv",
            "live-2",
            MediaKind::LiveChannel,
            "\u{0423}\u{043a}\u{0440}\u{0430}\u{0457}\u{043d}\u{0430} 24",
            "News",
        ),
        make_item(
            "sweettv",
            "live-3",
            MediaKind::LiveChannel,
            "\u{041a}\u{0456}\u{043d}\u{043e} Plus",
            "\u{0424}\u{0456}\u{043b}\u{044c}\u{043c}",
        ),
        make_item(
            "sweettv",
            "live-4",
            MediaKind::LiveChannel,
            "Sport 1 HD",
            "Sport",
        ),
    ];
    let vod_items = vec![
        make_item(
            "sweettv",
            "vod-1",
            MediaKind::Movie,
            "\u{0422}\u{0456}\u{043d}\u{0456} \u{043f}\u{0440}\u{0435}\u{0434}\u{043a}\u{0456}\u{0432}",
            "Drama",
        ),
        make_item(
            "sweettv",
            "vod-2",
            MediaKind::Movie,
            "Alpine Drift",
            "Action",
        ),
        make_item(
            "sweettv",
            "vod-3",
            MediaKind::Movie,
            "\u{041a}\u{0438}\u{0457}\u{0432} Night",
            "Doc",
        ),
    ];
    store
        .commit_catalog_batch(&sweettv, "live", live_items, freshness())
        .expect("commit live batch");
    store
        .commit_catalog_batch(&sweettv, "vod", vod_items, freshness())
        .expect("commit vod batch");
    // Unrelated provider must not leak into sweettv live/vod lists.
    store
        .commit_catalog_batch(
            &ProviderId("mock".to_owned()),
            "live",
            vec![make_item(
                "mock",
                "mock-1",
                MediaKind::LiveChannel,
                "Mock Leak Channel",
                "Mock",
            )],
            freshness(),
        )
        .expect("commit mock batch");
    Arc::new(store)
}

fn accent_focus_rects(frame: &UiFrame) -> Vec<RectU32> {
    frame
        .ops
        .iter()
        .filter_map(|op| match op {
            DrawOp::Rect { dst, color, .. } if *color == FOCUS_ACCENT => Some(*dst),
            _ => None,
        })
        .collect()
}

fn focus_border_origin(frame: &UiFrame) -> (u32, u32, u32) {
    let rects = accent_focus_rects(frame);
    assert!(
        rects.len() >= 4,
        "expected at least 4 #38BDF8 focus border rects, got {}",
        rects.len()
    );
    let min_x = rects.iter().map(|r| r.x).min().unwrap_or(0);
    let min_y = rects.iter().map(|r| r.y).min().unwrap_or(0);
    let max_x = rects.iter().map(|r| r.x + r.width).max().unwrap_or(0);
    (min_x, min_y, max_x.saturating_sub(min_x))
}

#[test]
fn font_loader_loads_dejavu_sans_and_uploads_alpha8_glyphs() {
    assert_eq!(
        DEFAULT_FONT_PATH,
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"
    );
    let vp = ViewportSpec {
        width: 1280,
        height: 720,
        surface_epoch: 0,
    };
    let catalog = seeded_catalog();
    let mut host = load_tv_screen_host(vp, Some(Path::new(DEFAULT_FONT_PATH)));
    let content = build_screen_content(&catalog, TvScreen::Home, 0, 65, false, "stopped");
    host.set_content(content);

    let surface = RecordingSurface::new(vp.width, vp.height);
    let frame = host
        .render_screen(TvScreen::Home, 1, &NoopAssets, &surface)
        .expect("render_screen with DejaVuSans should succeed");

    let alpha_uploads = surface.alpha8_glyph_uploads();
    assert!(
        !alpha_uploads.is_empty(),
        "expected at least one Alpha8 GlyphAtlas upload when DejaVuSans.ttf is loaded"
    );
    assert!(
        alpha_uploads[0].width > 0 && alpha_uploads[0].height > 0,
        "Alpha8 atlas dimensions must be non-zero"
    );
    assert!(
        alpha_uploads[0].bytes.iter().any(|&b| b > 0),
        "expected non-empty rasterized glyph coverage bytes in Alpha8 atlas"
    );
    assert!(
        frame
            .ops
            .iter()
            .any(|op| matches!(op, DrawOp::TexturedQuad { key: TextureKey::GlyphAtlas(_), .. })),
        "expected DrawOp::TexturedQuad referencing GlyphAtlas"
    );
}

#[test]
fn font_loader_falls_back_gracefully_when_missing_or_corrupt() {
    let vp = ViewportSpec {
        width: 1280,
        height: 720,
        surface_epoch: 0,
    };
    let missing = Path::new("/tmp/ka8b-nonexistent-font-file.ttf");
    let corrupt = Path::new("/tmp/ka8b-corrupt-font-file.ttf");
    std::fs::write(corrupt, b"not a valid ttf font").expect("write corrupt temp font");

    for path in [missing, corrupt] {
        let mut host = load_tv_screen_host(vp, Some(path));
        let surface = RecordingSurface::new(vp.width, vp.height);
        let frame = host
            .render_screen(TvScreen::Home, 1, &NoopAssets, &surface)
            .expect("render_screen must succeed without font atlas");
        assert!(!frame.ops.is_empty(), "frame should still contain layout ops");
        assert!(
            surface.alpha8_glyph_uploads().is_empty(),
            "missing or corrupt font must not upload Alpha8 glyph atlas"
        );
    }

    let _ = std::fs::remove_file(corrupt);
}

#[test]
fn build_screen_content_binds_sweettv_live_and_vod_scopes_and_state() {
    let catalog = seeded_catalog();

    let home = build_screen_content(&catalog, TvScreen::Home, 1, 70, false, "playing");
    assert_eq!(home.items.len(), 4);
    assert_eq!(home.focused_index, 1);
    assert_eq!(home.volume, 70);
    assert!(!home.muted);
    assert_eq!(home.playback_status, "playing");
    assert!(
        home.items
            .iter()
            .any(|i| i.title == "\u{041f}\u{0435}\u{0440}\u{0448}\u{0438}\u{0439} HD"),
        "expected Cyrillic+Latin live title in Home content"
    );
    assert!(
        home.items
            .iter()
            .any(|i| i.title == "\u{0423}\u{043a}\u{0440}\u{0430}\u{0457}\u{043d}\u{0430} 24"),
        "expected Ukrainian Cyrillic title in Home content"
    );
    assert!(
        !home.items.iter().any(|i| i.title == "Mock Leak Channel"),
        "non-sweettv provider items must not appear"
    );

    let channels = build_screen_content(&catalog, TvScreen::Channels, 99, 30, true, "paused");
    assert_eq!(channels.items.len(), 4);
    assert_eq!(channels.focused_index, 3, "focused_index must clamp to last item");
    assert!(channels.muted);
    assert_eq!(channels.volume, 30);
    assert_eq!(channels.playback_status, "paused");

    let movies = build_screen_content(&catalog, TvScreen::Movies, 0, 50, false, "stopped");
    assert_eq!(movies.items.len(), 3);
    assert!(
        movies
            .items
            .iter()
            .any(|i| i.title == "\u{0422}\u{0456}\u{043d}\u{0456} \u{043f}\u{0440}\u{0435}\u{0434}\u{043a}\u{0456}\u{0432}"),
        "expected Cyrillic VOD title in Movies content"
    );
    assert!(
        movies.items.iter().any(|i| i.title == "Alpine Drift"),
        "expected Latin VOD title in Movies content"
    );

    let cat_screen = build_screen_content(&catalog, TvScreen::Catalog, 2, 80, false, "playing");
    assert_eq!(cat_screen.items.len(), 3);
    assert_eq!(cat_screen.focused_index, 2);
}

#[test]
fn live_state_render_and_present_uses_screen_host_and_uploads_alpha8() {
    let catalog = seeded_catalog();
    let mut state = LiveState::new_headless(
        1280,
        720,
        catalog,
        Some(Path::new(DEFAULT_FONT_PATH)),
        Arc::new(NoopLiveMediaPort),
    );
    let surface = RecordingSurface::new(1280, 720);

    let frame = state
        .render_to_surface(&surface)
        .expect("render_to_surface should succeed");
    state
        .render_and_present()
        .expect("render_and_present should succeed");

    assert_eq!(state.presented_frames(), 1);
    assert!(!frame.ops.is_empty());
    assert!(
        !surface.alpha8_glyph_uploads().is_empty(),
        "LiveState must upload Alpha8 glyph atlas when font file is available"
    );
    assert!(
        surface
            .alpha8_glyph_uploads()
            .iter()
            .any(|u| u.bytes.iter().any(|&b| b > 0)),
        "uploaded Alpha8 glyph atlas must contain rasterized glyph pixels"
    );
    let focus_rects = accent_focus_rects(&frame);
    assert!(
        focus_rects.len() >= 4,
        "expected #38BDF8 focus border rects from TvScreenHost content scene, got {}",
        focus_rects.len()
    );
    assert!(
        surface.last_frame().is_some(),
        "expected frame to be submitted via DisplaySurfacePort"
    );
}

#[test]
fn live_state_navigation_moves_focus_border_across_catalog_items() {
    let catalog = seeded_catalog();
    let mut state = LiveState::new_headless(
        1280,
        720,
        catalog,
        Some(Path::new(DEFAULT_FONT_PATH)),
        Arc::new(NoopLiveMediaPort),
    );

    let surface = RecordingSurface::new(1280, 720);
    let f0 = state.render_to_surface(&surface).expect("render focus 0");
    let (x0, y0, _) = focus_border_origin(&f0);
    assert_eq!(state.focus_index(), 0);

    assert!(state.handle_key("Right"));
    assert_eq!(state.focus_index(), 1);
    let f1 = state.render_to_surface(&surface).expect("render focus 1");
    let (x1, y1, _) = focus_border_origin(&f1);
    assert!(
        x1 > x0 && y1 == y0,
        "Right should move #38BDF8 focus border rightward: ({x0},{y0}) -> ({x1},{y1})"
    );

    assert!(state.handle_key("Down"));
    assert_eq!(state.focus_index(), 2);
    let f2 = state.render_to_surface(&surface).expect("render focus 2");
    let (x2, y2, _) = focus_border_origin(&f2);
    assert_ne!(
        (x2, y2),
        (x1, y1),
        "Down should move #38BDF8 focus border to the next item"
    );

    assert!(state.handle_key("Left"));
    assert_eq!(state.focus_index(), 1);
}

#[test]
fn live_state_switches_to_movies_and_renders_vod_scope() {
    let catalog = seeded_catalog();
    let mut state = LiveState::new_headless(
        1280,
        720,
        catalog,
        Some(Path::new(DEFAULT_FONT_PATH)),
        Arc::new(NoopLiveMediaPort),
    );

    let surface = RecordingSurface::new(1280, 720);
    let home_frame = state.render_to_surface(&surface).expect("render Home");
    let (_, _, home_card_w) = focus_border_origin(&home_frame);

    state.set_screen(TvScreen::Movies);
    let movies_frame = state.render_to_surface(&surface).expect("render Movies");
    let (_, _, movies_card_w) = focus_border_origin(&movies_frame);

    assert!(
        movies_card_w > home_card_w,
        "Movies (3 vod items) should render wider cards than Home (4 live items): movies={movies_card_w}, home={home_card_w}"
    );
}

#[test]
fn live_state_renders_gracefully_with_empty_catalog() {
    let empty = Arc::new(SqliteCatalogStore::open_in_memory().expect("open empty catalog"));
    let mut state = LiveState::new_headless(
        1280,
        720,
        empty,
        Some(Path::new(DEFAULT_FONT_PATH)),
        Arc::new(NoopLiveMediaPort),
    );

    let surface = RecordingSurface::new(1280, 720);
    let frame = state
        .render_to_surface(&surface)
        .expect("empty catalog must still render");
    state
        .render_and_present()
        .expect("empty catalog must still present");

    assert!(!frame.ops.is_empty());
    assert_eq!(state.presented_frames(), 1);
}

#[test]
fn live_state_renders_gracefully_with_missing_font_and_empty_catalog() {
    let empty = Arc::new(SqliteCatalogStore::open_in_memory().expect("open empty catalog"));
    let mut state = LiveState::new_headless(
        1280,
        720,
        empty,
        Some(Path::new("/tmp/ka8b-missing-font-fallback.ttf")),
        Arc::new(NoopLiveMediaPort),
    );

    let surface = RecordingSurface::new(1280, 720);
    let frame = state
        .render_to_surface(&surface)
        .expect("missing font + empty catalog must still render");
    state
        .render_and_present()
        .expect("missing font + empty catalog must still present");

    assert!(!frame.ops.is_empty());
    assert!(surface.alpha8_glyph_uploads().is_empty());
    assert_eq!(state.presented_frames(), 1);
}