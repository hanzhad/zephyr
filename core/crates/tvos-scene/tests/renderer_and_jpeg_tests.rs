use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use tvos_protocol::{
    AbrCap, AudioOutput, CecPowerState, ChannelSummary, CoreEvent, DimensionValue, ImageProvider,
    LocaleCode, NavigationKey, NetworkKind, PlayerSnapshot, SystemStateSnapshot, TextStyle,
    TvOsHostEvent, ViewStyle, decode_preview_frame, encode_preview_frame,
};
use tvos_scene::{
    CursorOverlayState, HeadlessRenderer, MAX_GPU_TEXTURES, MAX_GPU_TEXTURE_BYTES, PREVIEW_HEIGHT,
    PREVIEW_WIDTH, SceneEngine, SceneGraph, SceneOp, TV_VIEWPORT_HEIGHT, TV_VIEWPORT_WIDTH,
};

struct MockImageProvider;

impl ImageProvider for MockImageProvider {
    fn get_rgba(&self, cache_uri: &str) -> Option<(u32, u32, Vec<u8>)> {
        if cache_uri == "cache://logo/ch_stb" {
            let w = 64u32;
            let h = 64u32;
            let mut rgba = Vec::with_capacity((w * h * 4) as usize);
            for _ in 0..(w * h) {
                rgba.extend_from_slice(&[0x00, 0xD2, 0xC6, 0xFF]);
            }
            return Some((w, h, rgba));
        }
        None
    }
}

/// Parses JPEG SOF0/SOF2 frame dimensions directly from JPEG bytes to verify 640x360 output.
fn parse_jpeg_dimensions(jpeg: &[u8]) -> Option<(u16, u16)> {
    if jpeg.len() < 4 || jpeg[0] != 0xFF || jpeg[1] != 0xD8 {
        return None;
    }
    let mut i = 2usize;
    while i + 3 < jpeg.len() {
        if jpeg[i] != 0xFF {
            i += 1;
            continue;
        }
        while i < jpeg.len() && jpeg[i] == 0xFF {
            i += 1;
        }
        if i >= jpeg.len() {
            break;
        }
        let marker = jpeg[i];
        i += 1;
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        if marker == 0x00 || (0xD0..=0xD8).contains(&marker) || marker == 0x01 {
            continue;
        }
        if i + 2 > jpeg.len() {
            break;
        }
        let seg_len = u16::from_be_bytes([jpeg[i], jpeg[i + 1]]) as usize;
        if seg_len < 2 || i + seg_len > jpeg.len() {
            break;
        }
        if matches!(marker, 0xC0..=0xC2) && seg_len >= 7 {
            let height = u16::from_be_bytes([jpeg[i + 3], jpeg[i + 4]]);
            let width = u16::from_be_bytes([jpeg[i + 5], jpeg[i + 6]]);
            return Some((width, height));
        }
        i += seg_len;
    }
    None
}

#[test]
fn headless_egl_femtovg_renders_1080p_fbo_and_captures_640x360_0x02_jpeg() {
    let mut scene = SceneGraph::default();
    scene.set_cursor_overlay(Some(CursorOverlayState {
        x: 320.0,
        y: 220.0,
        visible: true,
        pressed: true,
    }));

    scene.apply_ops(
        vec![
            SceneOp::CreateView {
                id: 1,
                style: ViewStyle {
                    width: Some(DimensionValue::Px(800.0)),
                    height: Some(DimensionValue::Px(400.0)),
                    top: Some(100.0),
                    left: Some(100.0),
                    padding: Some(24.0),
                    background_color: Some(0x1624_3EFF),
                    border_radius: Some(18.0),
                    border_width: Some(4.0),
                    border_color: Some(0x00D2_C6FF),
                    overflow: Some("hidden".to_owned()),
                    opacity: Some(0.95),
                    ..Default::default()
                },
            },
            SceneOp::CreateImage {
                id: 2,
                src: "cache://logo/ch_stb".to_owned(),
                style: ViewStyle {
                    width: Some(DimensionValue::Px(160.0)),
                    height: Some(DimensionValue::Px(90.0)),
                    border_radius: Some(10.0),
                    ..Default::default()
                },
            },
            SceneOp::CreateText {
                id: 3,
                text: "Українське телебачення і прямий ефір з довгим заголовком для перевірки обрізання"
                    .to_owned(),
                style: TextStyle {
                    view: ViewStyle {
                        width: Some(DimensionValue::Px(500.0)),
                        ..Default::default()
                    },
                    color: Some(0xF2F3_F5FF),
                    font_size: Some(30.0),
                    font_weight: Some(700),
                    text_align: Some("left".to_owned()),
                },
                max_lines: 1,
            },
            SceneOp::AppendChild {
                parent_id: 0,
                child_id: 1,
            },
            SceneOp::AppendChild {
                parent_id: 1,
                child_id: 2,
            },
            SceneOp::AppendChild {
                parent_id: 1,
                child_id: 3,
            },
        ],
        0,
    );

    let mut renderer = HeadlessRenderer::new_1080p(&scene).expect("create headless EGL/GLES renderer");
    assert_eq!(renderer.width(), TV_VIEWPORT_WIDTH);
    assert_eq!(renderer.height(), TV_VIEWPORT_HEIGHT);

    let provider = MockImageProvider;
    renderer
        .render_scene(&mut scene, Some(&provider), 0, true)
        .expect("render 1080p UI FBO");

    let rgba = renderer.read_fbo_rgba_top_down().expect("read FBO RGBA");
    assert_eq!(
        rgba.len(),
        (TV_VIEWPORT_WIDTH as usize) * (TV_VIEWPORT_HEIGHT as usize) * 4
    );

    let non_zero_pixels = rgba.as_chunks::<4>().0.iter().filter(|px| px[3] > 0).count();
    assert!(
        non_zero_pixels > 50_000,
        "expected non-zero UI pixels on 1080p FBO, got {non_zero_pixels}"
    );

    // Corner outside any UI element remains transparent (no video plane baked into UI FBO)
    let bottom_right_idx = ((1079 * TV_VIEWPORT_WIDTH as usize) + 1919) * 4;
    assert_eq!(rgba[bottom_right_idx + 3], 0);

    // Inside the mock cache://logo/ch_stb image (located around x=124..284, y=124..214)
    let img_center_idx = ((160 * TV_VIEWPORT_WIDTH as usize) + 180) * 4;
    assert!(rgba[img_center_idx + 1] > 150, "expected teal pixel from MockImageProvider");

    // Capture 640x360 UI-only preview frame and 0x02 packet
    let packet = renderer
        .capture_preview_packet(&mut scene, Some(&provider), 0, true, 42_000)
        .expect("capture 0x02 preview packet");

    let decoded = decode_preview_frame(&packet).expect("decode 0x02 binary frame");
    assert!(decoded.drm_masked);
    assert_eq!(decoded.timestamp_ms, 42_000);
    assert!(decoded.jpeg.starts_with(&[0xFF, 0xD8]));
    assert!(decoded.jpeg.ends_with(&[0xFF, 0xD9]));
    assert_eq!(
        parse_jpeg_dimensions(&decoded.jpeg),
        Some((PREVIEW_WIDTH as u16, PREVIEW_HEIGHT as u16))
    );
}

fn tv_shell_bundle_path() -> PathBuf {
    let client_dir = std::env::var_os("ZEPHYR_CLIENT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../client"));
    client_dir.join("apps/tv-shell/dist/tv-shell.js")
}

#[test]
fn scene_engine_renders_real_tv_shell_and_produces_preview_frame() {
    let bundle_path = tv_shell_bundle_path();
    if !bundle_path.exists() {
        eprintln!(
            "SKIP scene_engine_renders_real_tv_shell_and_produces_preview_frame: optional built artifact missing at {} (build @tvos/tv-shell or set ZEPHYR_CLIENT_DIR)",
            bundle_path.display()
        );
        return;
    }

    let mut engine = SceneEngine::new(None).expect("create SceneEngine");
    engine
        .load_bundle_file(&bundle_path, 1_000)
        .expect("load tv-shell.js");

    engine
        .dispatch_event(
            &TvOsHostEvent::from(CoreEvent::SystemState {
                system: SystemStateSnapshot {
                    lang: LocaleCode::Ru,
                    audio_out: AudioOutput::Hdmi,
                    cec_state: CecPowerState::On,
                    quality_cap: AbrCap::P1080,
                    favourites: Vec::new(),
                    resume_positions: std::collections::BTreeMap::new(),
                    yt_keys_configured: true,
                    yt_signed_in: true,
                    yt_profiles: None,
                    active_yt_profile_id: None,
                    yt_has_channel: None,
                    sweettv_signed_in: true,
                    device_ip: "127.0.0.1".to_owned(),
                    network_kind: NetworkKind::Wifi,
                },
            }),
            1_010,
        )
        .expect("dispatch SYSTEM_STATE");

    engine
        .dispatch_event(
            &TvOsHostEvent::from(CoreEvent::welcome(
                PlayerSnapshot::idle(1_020),
                vec![ChannelSummary {
                    id: "ch_1".to_owned(),
                    number: 1,
                    title: "Первый канал".to_owned(),
                    logo_uri: "cache://logo/ch_stb".to_owned(),
                    archive_hours: 72,
                    categories: Some(vec!["main".to_owned()]),
                    favourite: Some(false),
                }],
            )),
            1_020,
        )
        .expect("dispatch WELCOME");

    engine
        .dispatch_event(&TvOsHostEvent::key_input(NavigationKey::Ok, false), 1_030)
        .expect("dispatch OK");

    let provider = MockImageProvider;
    let frame = engine
        .capture_preview_frame(Some(&provider), 1_040, true, 1_040)
        .expect("capture preview frame");

    assert!(frame.drm_masked);
    assert_eq!(frame.timestamp_ms, 1_040);
    assert_eq!(
        parse_jpeg_dimensions(&frame.jpeg),
        Some((PREVIEW_WIDTH as u16, PREVIEW_HEIGHT as u16))
    );

    let encoded = encode_preview_frame(&frame).expect("encode 0x02 packet");
    assert_eq!(encoded[0], 0x02);
    assert_eq!(encoded[1], 1);
}

type RgbaImageMap = HashMap<String, (u32, u32, Vec<u8>)>;

struct MutableImageProvider {
    images: Mutex<RgbaImageMap>,
}

impl MutableImageProvider {
    fn new() -> Self {
        Self {
            images: Mutex::new(HashMap::new()),
        }
    }

    fn insert_solid(&self, uri: &str, w: u32, h: u32, rgba: [u8; 4]) {
        let mut buf = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..(w * h) {
            buf.extend_from_slice(&rgba);
        }
        self.images
            .lock()
            .expect("lock images")
            .insert(uri.to_owned(), (w, h, buf));
    }
}

impl ImageProvider for MutableImageProvider {
    fn get_rgba(&self, cache_uri: &str) -> Option<(u32, u32, Vec<u8>)> {
        self.images.lock().expect("lock images").get(cache_uri).cloned()
    }
}

#[test]
fn cache_uri_late_population_renders_without_fallback_poisoning() {
    let mut scene = SceneGraph::default();
    scene.apply_ops(
        vec![
            SceneOp::CreateImage {
                id: 1,
                src: "cache://poster/late_item".to_owned(),
                style: ViewStyle {
                    width: Some(DimensionValue::Px(200.0)),
                    height: Some(DimensionValue::Px(200.0)),
                    ..Default::default()
                },
            },
            SceneOp::AppendChild {
                parent_id: 0,
                child_id: 1,
            },
        ],
        0,
    );

    let provider = MutableImageProvider::new();
    let mut renderer = HeadlessRenderer::new_1080p(&scene).expect("create renderer");

    // Frame 1: cache miss -> fallback plate is used, NOT cached under cache://poster/late_item
    renderer
        .render_scene(&mut scene, Some(&provider), 0, false)
        .expect("render frame 1 miss");
    assert_eq!(renderer.cached_image_count(), 0);

    // Populate RamStore / ImageProvider and re-render WITHOUT clearing renderer cache
    provider.insert_solid("cache://poster/late_item", 64, 64, [0x10, 0xF0, 0x20, 0xFF]);
    renderer
        .render_scene(&mut scene, Some(&provider), 16, false)
        .expect("render frame 2 hit");
    assert_eq!(renderer.cached_image_count(), 1);

    let rgba = renderer.read_fbo_rgba_top_down().expect("readback");
    let px = ((100 * TV_VIEWPORT_WIDTH as usize) + 100) * 4;
    assert!(rgba[px + 1] > 200 && rgba[px] < 50, "expected green populated poster");
}

#[test]
fn gpu_image_cache_evicts_lru_within_count_and_byte_caps() {
    let mut scene = SceneGraph::default();
    scene.apply_ops(
        vec![
            SceneOp::CreateImage {
                id: 1,
                src: "cache://poster/0".to_owned(),
                style: ViewStyle {
                    width: Some(DimensionValue::Px(120.0)),
                    height: Some(DimensionValue::Px(120.0)),
                    ..Default::default()
                },
            },
            SceneOp::AppendChild {
                parent_id: 0,
                child_id: 1,
            },
        ],
        0,
    );

    let provider = MutableImageProvider::new();
    let mut renderer = HeadlessRenderer::new_1080p(&scene).expect("create renderer");

    // Insert 40 distinct 512x512 RGBA images (1 MiB each = 40 MiB total > 8 MiB & > 32 count cap)
    for i in 0..40u32 {
        let uri = format!("cache://poster/{i}");
        provider.insert_solid(&uri, 512, 512, [0x40, 0x80, 0xC0, 0xFF]);
        scene.apply_ops(vec![SceneOp::UpdateImage { id: 1, src: uri }], i64::from(i));
        renderer
            .render_scene(&mut scene, Some(&provider), i64::from(i), false)
            .expect("render frame");
        assert!(renderer.cached_image_count() <= MAX_GPU_TEXTURES);
        assert!(renderer.cached_image_bytes() <= MAX_GPU_TEXTURE_BYTES);
    }

    assert!(renderer.cached_image_count() <= 8);
    assert!(renderer.cached_image_bytes() <= MAX_GPU_TEXTURE_BYTES);
}
