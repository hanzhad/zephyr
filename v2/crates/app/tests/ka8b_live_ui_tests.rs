//! Failing `[test-writer]` integration tests for KA-8b clean live UI wiring:
//! 1. `app::DEFAULT_FONT_PATH` and `app::load_tv_screen_host(viewport, font_path)`.
//! 2. `app::build_screen_content(catalog, screen, focused_index, volume, muted, playback_status)`.
//! 3. `app::LiveStreamResolver` trait injectable into `LiveState::new_headless_with_resolver`
//!    (plus default `LiveState::new_headless`).
//! 4. `LiveState` caches the current screen's `Vec<MediaItem>` on init and `set_screen` only;
//!    `set_screen` resets `focus_index = 0` on screen change and clamps within bounds.
//! 5. Navigation: 10-item `Down` x9 reaches index 9; switching 10-item -> 2-item resets focus to 0;
//!    direct screen keys (`Channels`, `Movies`, `Catalog`, `Search`, `Settings`) switch screens
//!    via `set_screen` and stop playback cleanly when leaving `Player`/`PlayerOsd`.
//! 6. `Select` on populated catalog screens resolves the focused `MediaItem` via
//!    `LiveStreamResolver::resolve_item`, passes the dynamic URL (never `zephyr://live`) to
//!    `LiveMediaPort::load_url`, updates `now_playing` to `Some(item.title)`, and rolls back
//!    screen/playback/now_playing on `Err`.
//! 7. Valid font uploads at least one `TextureFormat::Alpha8` glyph texture via
//!    `TvScreenHost::render_screen`; missing font or empty catalog renders gracefully.
//!
//! Note on existing item type: `v2/crates/contracts/src/provider.rs` and
//! `catalog_sqlite::SqliteCatalogStore` use `contracts::provider::MediaItem`
//! (there is no `CatalogItem` struct in `v2/crates`).

use std::path::Path;
use std::sync::{Arc, Mutex};

use app::{
    build_screen_content, load_tv_screen_host, LiveMediaPort, LiveState, LiveStreamResolver,
    DEFAULT_FONT_PATH,
};
use bytes::Bytes;
use catalog_sqlite::SqliteCatalogStore;
use contracts::common::{AssetId, AssetVariant, PlaybackGen};
use contracts::data::{AssetPixelReadPort, CatalogIngestPort, DataError, DecodedRgba, FreshnessMeta};
use contracts::display::{
    DisplaySurfacePort, SurfaceError, TextureFormat, TextureKey, UiFrame, ViewportSpec,
};
use contracts::provider::{DrmScheme, MediaItem, MediaKind, ProviderId};
use ui_screen_tv::TvScreen;

const DEFAULT_LIVE_URL: &str = "zephyr://live";
const MISSING_FONT_PATH: &str = "/nonexistent/zephyr-missing-font.ttf";
const SWEETTV_PROVIDER: &str = "sweettv";
const SCOPE_LIVE: &str = "live";
const SCOPE_VOD: &str = "vod";

#[derive(Debug, Clone, PartialEq, Eq)]
enum MediaCall {
    LoadUrl { url: String, gen: PlaybackGen },
    SetPaused(bool),
    StopNonblocking,
    SetVolume(u8),
    SetMuted(bool),
}

#[derive(Default)]
struct RecordingMediaPort {
    calls: Mutex<Vec<MediaCall>>,
}

impl RecordingMediaPort {
    fn calls(&self) -> Vec<MediaCall> {
        self.calls.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn clear(&self) {
        self.calls.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

impl LiveMediaPort for RecordingMediaPort {
    fn load_url(&self, url: &str, gen: PlaybackGen) -> Result<(), String> {
        self.calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(MediaCall::LoadUrl {
                url: url.to_owned(),
                gen,
            });
        Ok(())
    }

    fn set_paused(&self, paused: bool) -> Result<(), String> {
        self.calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(MediaCall::SetPaused(paused));
        Ok(())
    }

    fn stop_nonblocking(&self) -> Result<(), String> {
        self.calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(MediaCall::StopNonblocking);
        Ok(())
    }

    fn set_volume(&self, volume: u8) -> Result<(), String> {
        self.calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(MediaCall::SetVolume(volume));
        Ok(())
    }

    fn set_muted(&self, muted: bool) -> Result<(), String> {
        self.calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(MediaCall::SetMuted(muted));
        Ok(())
    }
}

struct RecordingResolver {
    resolved_ids: Mutex<Vec<String>>,
    fail_with: Mutex<Option<String>>,
}

impl RecordingResolver {
    fn ok() -> Self {
        Self {
            resolved_ids: Mutex::new(Vec::new()),
            fail_with: Mutex::new(None),
        }
    }

    fn failing(msg: &str) -> Self {
        Self {
            resolved_ids: Mutex::new(Vec::new()),
            fail_with: Mutex::new(Some(msg.to_owned())),
        }
    }

    fn resolved_ids(&self) -> Vec<String> {
        self.resolved_ids
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

impl LiveStreamResolver for RecordingResolver {
    fn resolve_item(&self, item: &MediaItem) -> Result<String, String> {
        self.resolved_ids
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(item.id.clone());
        if let Some(err) = self.fail_with.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            return Err(err);
        }
        Ok(format!("https://stream.example.invalid/item/{}", item.id))
    }
}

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

#[derive(Debug, Clone, PartialEq, Eq)]
struct UploadedTexture {
    key: TextureKey,
    format: TextureFormat,
    len: usize,
}

struct RecordingSurface {
    viewport: ViewportSpec,
    uploads: Mutex<Vec<UploadedTexture>>,
    submitted_frames: Mutex<Vec<UiFrame>>,
}

impl RecordingSurface {
    fn new(width: u32, height: u32) -> Self {
        Self {
            viewport: ViewportSpec {
                width,
                height,
                surface_epoch: 0,
            },
            uploads: Mutex::new(Vec::new()),
            submitted_frames: Mutex::new(Vec::new()),
        }
    }

    fn uploads(&self) -> Vec<UploadedTexture> {
        self.uploads.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn submitted_count(&self) -> usize {
        self.submitted_frames
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len()
    }
}

impl DisplaySurfacePort for RecordingSurface {
    fn viewport(&self) -> ViewportSpec {
        self.viewport
    }

    fn upload_texture(
        &self,
        _epoch: u64,
        key: TextureKey,
        _w: u32,
        _h: u32,
        fmt: TextureFormat,
        bytes: Bytes,
    ) -> Result<(), SurfaceError> {
        self.uploads
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(UploadedTexture {
                key,
                format: fmt,
                len: bytes.len(),
            });
        Ok(())
    }

    fn submit_ui_frame(&self, frame: UiFrame) -> Result<(), SurfaceError> {
        self.submitted_frames
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(frame);
        Ok(())
    }
}

fn freshness() -> FreshnessMeta {
    FreshnessMeta {
        fetched_at_epoch_sec: 1_700_000_000,
        ttl_sec: 3600,
        etag: Some("ka8b-test".to_owned()),
    }
}

fn make_item(id: &str, title: &str, kind: MediaKind, category: &str) -> MediaItem {
    MediaItem {
        id: id.to_owned(),
        provider: ProviderId(SWEETTV_PROVIDER.to_owned()),
        kind,
        title: title.to_owned(),
        category: Some(category.to_owned()),
        poster_asset: None,
        duration_sec: None,
        drm_scheme: DrmScheme::None,
    }
}

fn seed_live_items(store: &SqliteCatalogStore, count: usize, prefix: &str) {
    let items: Vec<MediaItem> = (0..count)
        .map(|i| {
            make_item(
                &format!("{prefix}-live-{i:02}"),
                &format!("\u{041A}\u{0430}\u{043D}\u{0430}\u{043B} {i:02}"),
                MediaKind::LiveChannel,
                "News",
            )
        })
        .collect();
    store
        .commit_catalog_batch(
            &ProviderId(SWEETTV_PROVIDER.to_owned()),
            SCOPE_LIVE,
            items,
            freshness(),
        )
        .expect("seed live catalog batch");
}

fn seed_vod_items(store: &SqliteCatalogStore, count: usize, prefix: &str) {
    let items: Vec<MediaItem> = (0..count)
        .map(|i| {
            make_item(
                &format!("{prefix}-vod-{i:02}"),
                &format!("\u{0424}\u{0456}\u{043B}\u{044C}\u{043C} {i:02}"),
                MediaKind::Movie,
                "Drama",
            )
        })
        .collect();
    store
        .commit_catalog_batch(
            &ProviderId(SWEETTV_PROVIDER.to_owned()),
            SCOPE_VOD,
            items,
            freshness(),
        )
        .expect("seed vod catalog batch");
}

fn open_catalog() -> Arc<SqliteCatalogStore> {
    Arc::new(SqliteCatalogStore::open_in_memory().expect("open in-memory sqlite catalog"))
}

#[test]
fn default_font_path_and_load_tv_screen_host_handle_valid_and_missing_fonts() {
    assert!(!DEFAULT_FONT_PATH.is_empty(), "DEFAULT_FONT_PATH must not be empty");
    assert!(
        DEFAULT_FONT_PATH.ends_with(".ttf"),
        "DEFAULT_FONT_PATH should reference a TTF font, got {DEFAULT_FONT_PATH}"
    );

    let viewport = ViewportSpec {
        width: 1280,
        height: 720,
        surface_epoch: 0,
    };

    let catalog = open_catalog();
    seed_live_items(&catalog, 2, "font");
    let content = build_screen_content(&catalog, TvScreen::Home, 0, 65, false, "stopped");

    // Valid font path uploads at least one Alpha8 glyph atlas texture.
    let mut host = load_tv_screen_host(viewport, Path::new(DEFAULT_FONT_PATH));
    host.set_content(content);
    let surface = RecordingSurface::new(viewport.width, viewport.height);
    let frame = host
        .render_screen(TvScreen::Home, 1, &EmptyAssetPixels, &surface)
        .expect("render_screen with valid font must succeed");
    assert!(!frame.ops.is_empty(), "expected non-empty draw ops for populated Home");
    assert_eq!(surface.submitted_count(), 1);
    let uploads = surface.uploads();
    let alpha_uploads: Vec<_> = uploads
        .iter()
        .filter(|u| {
            matches!(u.key, TextureKey::GlyphAtlas(_))
                && u.format == TextureFormat::Alpha8
                && u.len > 0
        })
        .collect();
    assert!(
        !alpha_uploads.is_empty(),
        "expected at least one Alpha8 GlyphAtlas upload with valid font, got {uploads:?}"
    );

    // Missing font + empty catalog falls back gracefully without panic.
    let empty_catalog = open_catalog();
    let empty_content =
        build_screen_content(&empty_catalog, TvScreen::Home, 0, 50, true, "stopped");
    let mut fallback_host = load_tv_screen_host(viewport, Path::new(MISSING_FONT_PATH));
    fallback_host.set_content(empty_content);
    let fallback_surface = RecordingSurface::new(viewport.width, viewport.height);
    let fallback_frame = fallback_host
        .render_screen(TvScreen::Home, 2, &EmptyAssetPixels, &fallback_surface)
        .expect("render_screen with missing font and empty catalog must succeed");
    assert_eq!(fallback_surface.submitted_count(), 1);
    assert!(
        !fallback_frame.ops.is_empty(),
        "fallback screen should still emit non-empty geometry ops"
    );
    assert!(
        fallback_surface
            .uploads()
            .iter()
            .all(|u| u.format != TextureFormat::Alpha8),
        "missing font should not upload Alpha8 glyph atlas textures"
    );
}

#[test]
fn build_screen_content_maps_live_and_vod_scopes_from_sqlite_catalog() {
    let catalog = open_catalog();
    seed_live_items(&catalog, 3, "map");
    seed_vod_items(&catalog, 4, "map");

    for live_screen in [TvScreen::Home, TvScreen::Channels] {
        let content = build_screen_content(&catalog, live_screen, 1, 72, false, "playing");
        assert_eq!(content.items.len(), 3, "expected 3 live items for {live_screen:?}");
        assert!(
            content.items.iter().all(|c| c.id.starts_with("map-live-")),
            "expected live items for {live_screen:?}, got {:?}",
            content.items
        );
        assert_eq!(content.focused_index, 1);
        assert_eq!(content.volume, 72);
        assert!(!content.muted);
        assert_eq!(content.playback_status, "playing");
    }

    for vod_screen in [TvScreen::Movies, TvScreen::Catalog] {
        let content = build_screen_content(&catalog, vod_screen, 2, 40, true, "paused");
        assert_eq!(content.items.len(), 4, "expected 4 vod items for {vod_screen:?}");
        assert!(
            content.items.iter().all(|c| c.id.starts_with("map-vod-")),
            "expected vod items for {vod_screen:?}, got {:?}",
            content.items
        );
        assert_eq!(content.focused_index, 2);
        assert_eq!(content.volume, 40);
        assert!(content.muted);
        assert_eq!(content.playback_status, "paused");
    }

    let empty = open_catalog();
    let empty_content = build_screen_content(&empty, TvScreen::Home, 0, 65, false, "stopped");
    assert!(empty_content.items.is_empty());
}

#[test]
fn live_state_new_headless_default_initializes_cleanly() {
    let catalog = open_catalog();
    seed_live_items(&catalog, 2, "def");
    let media = Arc::new(RecordingMediaPort::default());
    let state = LiveState::new_headless(catalog, media);
    assert_eq!(state.screen(), TvScreen::Home);
    assert_eq!(state.focus_index(), 0);
    assert_eq!(state.playback(), "stopped");
    assert_eq!(state.now_playing(), None);
}

#[test]
fn navigation_ten_items_down_nine_and_screen_change_resets_focus() {
    let catalog = open_catalog();
    seed_live_items(&catalog, 10, "nav");
    seed_vod_items(&catalog, 2, "nav");

    let media = Arc::new(RecordingMediaPort::default());
    let resolver = Arc::new(RecordingResolver::ok());
    let mut state = LiveState::new_headless_with_resolver(catalog, media, resolver);

    for expected in 1..=9 {
        state.handle_key("Down").expect("Down key must succeed");
        assert_eq!(state.focus_index(), expected);
    }
    // Clamp at last item (index 9).
    state.handle_key("Down").expect("Down past end must clamp");
    assert_eq!(state.focus_index(), 9);

    // Move to focus_index == 5 on the 10-item screen.
    for _ in 0..4 {
        state.handle_key("Up").expect("Up key must succeed");
    }
    assert_eq!(state.focus_index(), 5);

    // Switching to a 2-item screen resets focus_index to 0.
    state.set_screen(TvScreen::Movies);
    assert_eq!(state.screen(), TvScreen::Movies);
    assert_eq!(state.focus_index(), 0);

    // Clamps at index 1 on the 2-item screen.
    for _ in 0..5 {
        state.handle_key("Down").expect("Down on 2-item screen must succeed");
    }
    assert_eq!(state.focus_index(), 1);
}

#[test]
fn live_state_caches_screen_items_until_set_screen() {
    let catalog = open_catalog();
    seed_live_items(&catalog, 5, "initial");

    let media = Arc::new(RecordingMediaPort::default());
    let resolver = Arc::new(RecordingResolver::ok());
    let mut state = LiveState::new_headless_with_resolver(
        Arc::clone(&catalog),
        Arc::clone(&media) as Arc<dyn LiveMediaPort>,
        Arc::clone(&resolver) as Arc<dyn LiveStreamResolver>,
    );

    // Replace SQLite live rows AFTER LiveState init.
    seed_live_items(&catalog, 2, "updated");

    // Cached 5 items remain active until set_screen is called.
    for expected in 1..=4 {
        state.handle_key("Down").expect("Down on cached screen must succeed");
        assert_eq!(state.focus_index(), expected);
    }
    state.handle_key("Select").expect("Select cached item must succeed");
    assert_eq!(
        resolver.resolved_ids(),
        vec!["initial-live-04".to_owned()],
        "Select must resolve from the cached item list, not re-query SQLite on every key"
    );

    // Reload via set_screen; now only the 2 updated items are cached and focus resets to 0.
    state.set_screen(TvScreen::Home);
    assert_eq!(state.focus_index(), 0);
    for _ in 0..5 {
        state.handle_key("Down").expect("Down on refreshed screen must succeed");
    }
    assert_eq!(state.focus_index(), 1);

    state.handle_key("Select").expect("Select refreshed item must succeed");
    assert_eq!(
        resolver.resolved_ids(),
        vec!["initial-live-04".to_owned(), "updated-live-01".to_owned()],
        "set_screen must refresh the cached items from SQLite"
    );
}

#[test]
fn direct_screen_keys_switch_screens_and_stop_playback_when_leaving_player() {
    let catalog = open_catalog();
    seed_live_items(&catalog, 3, "direct");
    seed_vod_items(&catalog, 3, "direct");

    let media = Arc::new(RecordingMediaPort::default());
    let resolver = Arc::new(RecordingResolver::ok());
    let mut state = LiveState::new_headless_with_resolver(
        catalog,
        Arc::clone(&media) as Arc<dyn LiveMediaPort>,
        resolver,
    );

    let targets = [
        ("Channels", TvScreen::Channels),
        ("Movies", TvScreen::Movies),
        ("Catalog", TvScreen::Catalog),
        ("Search", TvScreen::Search),
        ("Settings", TvScreen::Settings),
    ];

    for (key, expected_screen) in targets {
        state.handle_key(key).expect("direct screen key must succeed");
        assert_eq!(state.screen(), expected_screen, "key={key}");
        assert_eq!(state.focus_index(), 0, "focus should reset on key={key}");
    }

    // Start playback from a populated screen, then exit directly via each direct screen key.
    for (key, expected_screen) in targets {
        state.set_screen(TvScreen::Channels);
        media.clear();
        state.handle_key("Select").expect("Select to enter Player must succeed");
        assert_eq!(state.screen(), TvScreen::Player);
        assert_eq!(state.playback(), "playing");

        media.clear();
        state
            .handle_key(key)
            .expect("direct screen key from Player must succeed");
        assert_eq!(state.screen(), expected_screen, "key={key}");
        assert_eq!(state.playback(), "stopped", "playback must stop on key={key}");
        assert_eq!(state.focus_index(), 0, "focus must reset on key={key}");
        assert!(
            media.calls().contains(&MediaCall::StopNonblocking),
            "expected stop_nonblocking when leaving Player via {key}, got {:?}",
            media.calls()
        );
    }

    // Also verify leaving PlayerOsd stops playback cleanly.
    state.set_screen(TvScreen::Channels);
    state.handle_key("Select").expect("Select to enter Player");
    state.set_screen(TvScreen::PlayerOsd);
    assert_eq!(state.playback(), "playing");
    media.clear();
    state.handle_key("Movies").expect("Movies key from PlayerOsd must succeed");
    assert_eq!(state.screen(), TvScreen::Movies);
    assert_eq!(state.playback(), "stopped");
    assert!(media.calls().contains(&MediaCall::StopNonblocking));
}

#[test]
fn select_on_populated_screens_resolves_focused_item_and_updates_now_playing() {
    let catalog = open_catalog();
    seed_live_items(&catalog, 4, "sel");
    seed_vod_items(&catalog, 4, "sel");

    let cases = [
        (
            TvScreen::Home,
            "sel-live-02",
            "\u{041A}\u{0430}\u{043D}\u{0430}\u{043B} 02",
        ),
        (
            TvScreen::Channels,
            "sel-live-02",
            "\u{041A}\u{0430}\u{043D}\u{0430}\u{043B} 02",
        ),
        (
            TvScreen::Movies,
            "sel-vod-02",
            "\u{0424}\u{0456}\u{043B}\u{044C}\u{043C} 02",
        ),
        (
            TvScreen::Catalog,
            "sel-vod-02",
            "\u{0424}\u{0456}\u{043B}\u{044C}\u{043C} 02",
        ),
    ];

    for (screen, expected_id, expected_title) in cases {
        let media = Arc::new(RecordingMediaPort::default());
        let resolver = Arc::new(RecordingResolver::ok());
        let mut state = LiveState::new_headless_with_resolver(
            Arc::clone(&catalog),
            Arc::clone(&media) as Arc<dyn LiveMediaPort>,
            Arc::clone(&resolver) as Arc<dyn LiveStreamResolver>,
        );
        state.set_screen(screen);
        state.handle_key("Down").expect("Down 1");
        state.handle_key("Down").expect("Down 2");
        assert_eq!(state.focus_index(), 2);

        state.handle_key("Select").expect("Select must resolve and play");
        assert_eq!(state.screen(), TvScreen::Player, "screen={screen:?}");
        assert_eq!(state.playback(), "playing", "screen={screen:?}");
        assert_eq!(
            state.now_playing(),
            Some(expected_title),
            "now_playing mismatch for {screen:?}"
        );
        assert_eq!(resolver.resolved_ids(), vec![expected_id.to_owned()]);

        let expected_url = format!("https://stream.example.invalid/item/{expected_id}");
        let loaded_urls: Vec<String> = media
            .calls()
            .into_iter()
            .filter_map(|c| match c {
                MediaCall::LoadUrl { url, .. } => Some(url),
                _ => None,
            })
            .collect();
        assert_eq!(loaded_urls, vec![expected_url]);
        assert!(
            loaded_urls.iter().all(|u| u != DEFAULT_LIVE_URL),
            "Select must never fall back to hardcoded DEFAULT_LIVE_URL"
        );
    }
}

#[test]
fn select_rolls_back_screen_and_playback_when_resolver_returns_err() {
    let catalog = open_catalog();
    seed_live_items(&catalog, 3, "err");

    let media = Arc::new(RecordingMediaPort::default());
    let resolver = Arc::new(RecordingResolver::failing("upstream 503"));
    let mut state = LiveState::new_headless_with_resolver(
        catalog,
        Arc::clone(&media) as Arc<dyn LiveMediaPort>,
        Arc::clone(&resolver) as Arc<dyn LiveStreamResolver>,
    );
    state.set_screen(TvScreen::Channels);
    state.handle_key("Down").expect("Down");
    assert_eq!(state.focus_index(), 1);

    let err = state
        .handle_key("Select")
        .expect_err("Select must return Err when resolver fails");
    assert!(
        err.contains("upstream 503"),
        "expected resolver error message to propagate, got: {err}"
    );
    assert_eq!(resolver.resolved_ids(), vec!["err-live-01".to_owned()]);
    assert_eq!(state.screen(), TvScreen::Channels);
    assert_eq!(state.playback(), "stopped");
    assert_eq!(state.now_playing(), None);
    assert!(
        media
            .calls()
            .iter()
            .all(|c| !matches!(c, MediaCall::LoadUrl { .. })),
        "load_url must not be called when resolver fails"
    );
}
