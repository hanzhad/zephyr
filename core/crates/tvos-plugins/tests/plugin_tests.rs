use std::collections::BTreeMap;

use tvos_plugins::{
    DEFAULT_PLUGIN_MEMORY_LIMIT_BYTES, DEFAULT_QUICKJS_TIMEOUT_MS, DEFAULT_WASM_FUEL_CAP,
    HandoffRequest, PluginArtifact, PluginError, PluginQuery, QuickJsPluginSandbox,
    QuickJsSandboxConfig, StreamProtocolKind, WasmPluginSandbox, WasmSandboxConfig,
    WebVideoCasterHandoff, ZeroUiMode, validate_plugin_manifest_and_probe,
};

const SAMPLE_JS: &str = include_str!("../fixtures/sample_zero_ui.js");
const SAMPLE_WAT: &[u8] = include_bytes!("../fixtures/streams_feed.wat");

#[test]
fn quickjs_sandbox_executes_tv_archive_and_vod_cinema_with_frozen_api() {
    let manifest_json = r#"{
        "id": "com.example.zero-ui",
        "name": "Sample Zero-UI",
        "version": "1.0.0",
        "runtime": "quickjs",
        "modes": ["tv_archive", "vod_cinema"]
    }"#;

    let report =
        validate_plugin_manifest_and_probe(manifest_json, PluginArtifact::QuickJs(SAMPLE_JS))
            .expect("valid quickjs plugin passes tvos check");

    assert_eq!(report.manifest.id, "com.example.zero-ui");
    assert_eq!(report.probe_batches.len(), 2);
    assert_eq!(report.probe_batches[0].mode, ZeroUiMode::TvArchive);
    assert_eq!(report.probe_batches[0].channels.len(), 1);
    assert_eq!(report.probe_batches[0].programs.len(), 1);
    assert_eq!(report.probe_batches[1].mode, ZeroUiMode::VodCinema);
    assert_eq!(report.probe_batches[1].items.len(), 1);

    // Verify frozen tvos object and absence of fs/process globals
    let mut sb = QuickJsPluginSandbox::new(QuickJsSandboxConfig::default()).unwrap();
    sb.load_script(
        r#"
        tvos.register(function(q) {
            "use strict";
            var frozen = Object.isFrozen(tvos) && Object.isFrozen(tvos.modes);
            var noFs = (typeof fs === "undefined") && (typeof process === "undefined") && (typeof require === "undefined");
            if (!frozen || !noFs) {
                throw new Error("sandbox escape");
            }
            var mutated = false;
            try { tvos.pluginVersion = 99; } catch (_) { mutated = true; }
            if (!mutated || tvos.pluginVersion !== 1) {
                throw new Error("tvos object was mutable");
            }
            return {
                mode: "streams_feed",
                streams: [{ url: "https://cdn.example.test/ok.m3u8", protocol: "hls" }],
                total: 1,
                offset: 0
            };
        });
        "#,
    )
    .unwrap();
    let res = sb
        .execute_query(&PluginQuery::probe(ZeroUiMode::StreamsFeed))
        .unwrap();
    assert_eq!(res.streams.len(), 1);
}

#[test]
fn quickjs_sandbox_enforces_timeout_and_memory_limit() {
    let mut sb_timeout = QuickJsPluginSandbox::new(QuickJsSandboxConfig {
        memory_limit_bytes: DEFAULT_PLUGIN_MEMORY_LIMIT_BYTES,
        stack_limit_bytes: 256 * 1024,
        timeout_ms: 40,
    })
    .unwrap();
    let err = sb_timeout.load_script("while (true) {}").unwrap_err();
    assert!(matches!(err, PluginError::Timeout { .. }), "got {err:?}");

    // 16 MiB default cap check
    assert_eq!(
        QuickJsSandboxConfig::default().memory_limit_bytes,
        16 * 1024 * 1024
    );
    assert_eq!(
        QuickJsSandboxConfig::default().timeout_ms,
        DEFAULT_QUICKJS_TIMEOUT_MS
    );

    let mut sb_mem = QuickJsPluginSandbox::new(QuickJsSandboxConfig {
        memory_limit_bytes: 512 * 1024,
        stack_limit_bytes: 256 * 1024,
        timeout_ms: 500,
    })
    .unwrap();
    let mem_err = sb_mem
        .load_script("var a = []; for (var i = 0; i < 1000000; i++) { a.push(new Array(1024).fill(i)); }")
        .unwrap_err();
    assert!(
        matches!(
            mem_err,
            PluginError::MemoryLimitExceeded | PluginError::QuickJs(_)
        ),
        "got {mem_err:?}"
    );
}

#[test]
fn wasm_sandbox_executes_wat_streams_feed_and_enforces_fuel_and_memory_limits() {
    let manifest_json = r#"{
        "id": "com.example.wasm-streams",
        "name": "WASM Streams Feed",
        "version": "0.1.0",
        "runtime": "wasm",
        "modes": ["streams_feed"]
    }"#;

    let report =
        validate_plugin_manifest_and_probe(manifest_json, PluginArtifact::Wasm(SAMPLE_WAT))
            .expect("valid wat streams_feed passes tvos check");
    assert_eq!(report.probe_batches.len(), 1);
    assert_eq!(report.probe_batches[0].streams.len(), 1);
    assert_eq!(
        report.probe_batches[0].streams[0].url,
        "https://cdn.example.test/live/master.m3u8"
    );
    assert!(report.fuel_consumed.unwrap() > 0);
    assert!(report.fuel_consumed.unwrap() < DEFAULT_WASM_FUEL_CAP);

    // Infinite loop hits fuel cap
    let spin_wat = br#"(module
      (memory (export "memory") 1)
      (func (export "tvos_run") (result i32)
        (loop $l (br $l))
        (i32.const 0)
      )
    )"#;
    let sb = WasmPluginSandbox::new(WasmSandboxConfig {
        max_fuel: 10_000,
        memory_limit_bytes: DEFAULT_PLUGIN_MEMORY_LIMIT_BYTES,
    })
    .unwrap();
    let fuel_err = sb
        .execute_module(spin_wat, &PluginQuery::probe(ZeroUiMode::StreamsFeed))
        .unwrap_err();
    assert!(
        matches!(fuel_err, PluginError::FuelExhausted { limit: 10_000 }),
        "got {fuel_err:?}"
    );

    // Memory grow beyond 16 MiB (256 pages * 64 KiB = 16 MiB; 300 pages > 16 MiB) is rejected
    let big_mem_wat = br#"(module
      (memory (export "memory") 300)
      (func (export "tvos_run") (result i32) (i32.const 0))
    )"#;
    let mem_err = sb
        .execute_module(big_mem_wat, &PluginQuery::probe(ZeroUiMode::StreamsFeed))
        .unwrap_err();
    assert!(
        matches!(mem_err, PluginError::MemoryLimitExceeded),
        "got {mem_err:?}"
    );

    // Dynamic (memory.grow ...) exceeding 16 MiB cap is also classified as MemoryLimitExceeded
    let dyn_grow_wat = br#"(module
      (memory (export "memory") 1)
      (func (export "tvos_run") (result i32)
        (drop (memory.grow (i32.const 300)))
        (i32.const 0)
      )
    )"#;
    let dyn_mem_err = sb
        .execute_module(dyn_grow_wat, &PluginQuery::probe(ZeroUiMode::StreamsFeed))
        .unwrap_err();
    assert!(
        matches!(dyn_mem_err, PluginError::MemoryLimitExceeded),
        "got {dyn_mem_err:?}"
    );

    // WASI / unknown external imports are rejected
    let wasi_wat = br#"(module
      (import "wasi_snapshot_preview1" "fd_write" (func (param i32 i32 i32 i32) (result i32)))
      (memory (export "memory") 1)
      (func (export "tvos_run") (result i32) (i32.const 0))
    )"#;
    let wasi_err = sb
        .execute_module(wasi_wat, &PluginQuery::probe(ZeroUiMode::StreamsFeed))
        .unwrap_err();
    assert!(matches!(wasi_err, PluginError::Wasm(_)), "got {wasi_err:?}");
}

#[test]
fn tvos_check_rejects_secrets_invalid_modes_and_exceeded_caps() {
    // 1. Secret leaked in probe output
    let leaking_js = r#"
        tvos.register(function() {
            return {
                mode: "streams_feed",
                streams: [{
                    url: "https://cdn.example.test/live.m3u8",
                    protocol: "hls",
                    title: "Leaked " + "AIza" + "SyDaGmWKa4JsXZ-HjGw7ISLn_3namR12345"
                }],
                total: 1,
                offset: 0
            };
        });
    "#;
    let manifest = r#"{
        "id": "com.example.leak",
        "name": "Leaky",
        "version": "1.0.0",
        "runtime": "quickjs",
        "modes": ["streams_feed"]
    }"#;
    let leak_err =
        validate_plugin_manifest_and_probe(manifest, PluginArtifact::QuickJs(leaking_js))
            .unwrap_err();
    assert!(matches!(leak_err, PluginError::SecretRefused(_)), "got {leak_err:?}");

    // 2. Invalid ZeroUiMode
    let bad_mode_manifest = r#"{
        "id": "com.example.badmode",
        "name": "BadMode",
        "version": "1.0.0",
        "runtime": "quickjs",
        "modes": ["arbitrary_webview"]
    }"#;
    let mode_err = validate_plugin_manifest_and_probe(
        bad_mode_manifest,
        PluginArtifact::QuickJs(SAMPLE_JS),
    )
    .unwrap_err();
    assert!(
        matches!(mode_err, PluginError::InvalidZeroUiMode(_)),
        "got {mode_err:?}"
    );

    // 3. Exceeded memory / timeout / fuel caps
    let bad_cap_manifest = r#"{
        "id": "com.example.bigmem",
        "name": "BigMem",
        "version": "1.0.0",
        "runtime": "wasm",
        "modes": ["streams_feed"],
        "maxFuel": 5000000
    }"#;
    let cap_err =
        validate_plugin_manifest_and_probe(bad_cap_manifest, PluginArtifact::Wasm(SAMPLE_WAT))
            .unwrap_err();
    assert!(
        matches!(cap_err, PluginError::ResourceCapExceeded(_)),
        "got {cap_err:?}"
    );
}

#[test]
fn web_video_caster_handoff_validates_urls_and_sanitizes_headers() {
    let mut headers = BTreeMap::new();
    headers.insert("referer".to_owned(), "https://cinema.example.test/watch".to_owned());
    headers.insert("user-agent".to_owned(), "Mozilla/5.0  Test".to_owned());
    headers.insert("Cookie".to_owned(), "session=supersecret".to_owned());
    headers.insert("Authorization".to_owned(), "Bearer topsecret".to_owned());
    headers.insert("Host".to_owned(), "evil.example.com".to_owned());

    let res = WebVideoCasterHandoff::validate_and_normalize(&HandoffRequest {
        url: "  https://cdn.example.test/hls/master.m3u8?q=1080p#frag ".to_owned(),
        headers,
        title: Some("  Sample   Movie\n".to_owned()),
        user_agent: None,
        referer: None,
    })
    .expect("valid .m3u8 handoff");

    assert!(!res.browser_launched);
    assert_eq!(res.stream.protocol, StreamProtocolKind::Hls);
    assert_eq!(
        res.stream.url,
        "https://cdn.example.test/hls/master.m3u8?q=1080p"
    );
    assert_eq!(res.stream.title.as_deref(), Some("Sample Movie"));
    assert_eq!(
        res.stream.headers.get("Referer").map(String::as_str),
        Some("https://cinema.example.test/watch")
    );
    assert_eq!(
        res.stream.headers.get("User-Agent").map(String::as_str),
        Some("Mozilla/5.0 Test")
    );
    assert!(!res.stream.headers.contains_key("Cookie"));
    assert!(!res.stream.headers.contains_key("Authorization"));
    assert!(!res.stream.headers.contains_key("Host"));

    // Valid MP4
    let mp4 = WebVideoCasterHandoff::validate_and_normalize(&HandoffRequest {
        url: "http://cdn.example.test/video.MP4".to_owned(),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(mp4.stream.protocol, StreamProtocolKind::Mp4);

    // Reject non-http/https schemes and non-media extensions
    for bad_url in [
        "javascript:alert(1)",
        "file:///etc/passwd",
        "https://user:pass@cdn.example.test/live.m3u8",
        "https://cdn.example.test/index.html",
    ] {
        assert!(
            WebVideoCasterHandoff::validate_and_normalize(&HandoffRequest {
                url: bad_url.to_owned(),
                ..Default::default()
            })
            .is_err(),
            "expected {bad_url} to be rejected"
        );
    }

    // Reject CRLF header injection
    let mut crlf_headers = BTreeMap::new();
    crlf_headers.insert(
        "Referer".to_owned(),
        "https://ok.test/\r\nX-Injected: 1".to_owned(),
    );
    assert!(
        WebVideoCasterHandoff::validate_and_normalize(&HandoffRequest {
            url: "https://cdn.example.test/live.m3u8".to_owned(),
            headers: crlf_headers,
            ..Default::default()
        })
        .is_err()
    );
}
