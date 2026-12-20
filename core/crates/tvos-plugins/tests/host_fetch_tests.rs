use std::collections::BTreeMap;
use std::sync::Arc;

use tvos_plugins::{
    HostFetchPolicy, HostFetchRequest, HostFetchResponse, MockHostFetchBridge, PluginError,
    PluginManifest, PluginQuery, PluginRegistry, PluginRuntimeKind, SdNotifyState,
    WasmPluginSandbox, WasmSandboxConfig, ZeroUiMode, execute_guarded_fetch, parse_vcgencmd_clock,
    parse_vcgencmd_temp, parse_vcgencmd_throttled, send_sd_notify, validate_manifest_struct,
};

fn get_req(url: &str) -> HostFetchRequest {
    HostFetchRequest {
        method: "GET".to_owned(),
        url: url.to_owned(),
        headers: BTreeMap::new(),
        body: None,
        timeout_ms: None,
    }
}

#[test]
fn policy_enforces_domain_allowlist_and_wildcards() {
    let deny_all = HostFetchPolicy::default();
    assert!(matches!(
        deny_all.validate_request(&get_req("https://api.media-catalog.test/v1")),
        Err(PluginError::HostFetchDenied(_))
    ));

    let policy = HostFetchPolicy::for_hosts(["api.media-catalog.test", "*.cdn.example.test"]);
    assert!(
        policy
            .validate_request(&get_req("https://api.media-catalog.test/items"))
            .is_ok()
    );
    assert!(
        policy
            .validate_request(&get_req("https://eu1.cdn.example.test/stream.m3u8"))
            .is_ok()
    );
    assert!(
        policy
            .validate_request(&get_req("https://a.b.cdn.example.test/stream.m3u8"))
            .is_ok()
    );

    // Wildcard must not match bare apex or suffix-spoofed domains.
    assert!(matches!(
        policy.validate_request(&get_req("https://cdn.example.test/stream.m3u8")),
        Err(PluginError::HostFetchDenied(_))
    ));
    assert!(matches!(
        policy.validate_request(&get_req("https://evilcdn.example.test/stream.m3u8")),
        Err(PluginError::HostFetchDenied(_))
    ));
    assert!(matches!(
        policy.validate_request(&get_req("https://other.example.test/items")),
        Err(PluginError::HostFetchDenied(_))
    ));
}

#[test]
fn policy_enforces_https_only_methods_and_userinfo() {
    let mut policy = HostFetchPolicy::for_hosts(["api.media-catalog.test"]);
    assert!(matches!(
        policy.validate_request(&get_req("http://api.media-catalog.test/v1")),
        Err(PluginError::HostFetchDenied(_))
    ));
    assert!(matches!(
        policy.validate_request(&get_req("file:///etc/passwd")),
        Err(PluginError::HostFetchDenied(_))
    ));
    assert!(matches!(
        policy.validate_request(&get_req("https://user:pass@api.media-catalog.test/v1")),
        Err(PluginError::HostFetchDenied(_))
    ));

    policy.https_only = false;
    assert!(
        policy
            .validate_request(&get_req("http://api.media-catalog.test/v1"))
            .is_ok()
    );
    assert!(matches!(
        policy.validate_request(&get_req("ftp://api.media-catalog.test/v1")),
        Err(PluginError::HostFetchDenied(_))
    ));

    let post_req = HostFetchRequest {
        method: "POST".to_owned(),
        ..get_req("https://api.media-catalog.test/v1")
    };
    assert!(matches!(
        policy.validate_request(&post_req),
        Err(PluginError::HostFetchDenied(_))
    ));

    policy.allowed_methods.push("POST".to_owned());
    assert!(policy.validate_request(&post_req).is_ok());
}

#[test]
fn policy_blocks_ssrf_private_ips_and_localhost_even_if_allowlisted() {
    let ssrf_targets = [
        "https://localhost/admin",
        "https://sub.localhost/admin",
        "https://127.0.0.1/admin",
        "https://10.0.0.5/internal",
        "https://172.16.10.1/internal",
        "https://192.168.1.1/router",
        "https://169.254.169.254/latest/meta-data/",
        "https://100.64.0.1/cgnat",
        "https://0.0.0.0/",
        "https://[::1]/",
        "https://[fe80::1]/",
        "https://[fc00::1]/",
        "https://[::ffff:127.0.0.1]/",
        "https://metadata.google.internal/computeMetadata/v1/",
        "https://nas.local/share",
    ];

    let policy = HostFetchPolicy::for_hosts([
        "localhost",
        "*.localhost",
        "127.0.0.1",
        "10.0.0.5",
        "172.16.10.1",
        "192.168.1.1",
        "169.254.169.254",
        "100.64.0.1",
        "0.0.0.0",
        "::1",
        "fe80::1",
        "fc00::1",
        "::ffff:127.0.0.1",
        "metadata.google.internal",
        "*.local",
    ]);

    for url in ssrf_targets {
        let res = policy.validate_request(&get_req(url));
        assert!(
            matches!(res, Err(PluginError::HostFetchDenied(_))),
            "expected SSRF target {url} to be denied, got {res:?}"
        );
    }
}

#[test]
fn guarded_fetch_enforces_response_size_cap_and_timeout_clamping() {
    let bridge = MockHostFetchBridge::new();
    bridge.insert_response(
        "https://api.media-catalog.test/small",
        HostFetchResponse {
            status: 200,
            headers: BTreeMap::new(),
            body: "ok".to_owned(),
        },
    );
    bridge.insert_response(
        "https://api.media-catalog.test/huge",
        HostFetchResponse {
            status: 200,
            headers: BTreeMap::new(),
            body: "x".repeat(256),
        },
    );
    bridge.insert_timeout("https://api.media-catalog.test/slow");

    let mut policy = HostFetchPolicy::for_hosts(["api.media-catalog.test"]);
    policy.max_response_bytes = 64;
    policy.timeout_ms = 1_500;

    let mut req = get_req("https://api.media-catalog.test/small");
    req.timeout_ms = Some(9_999);
    let resp = execute_guarded_fetch(&bridge, &req, &policy).expect("small response succeeds");
    assert_eq!(resp.status, 200);
    assert_eq!(resp.body, "ok");

    let recorded = bridge.recorded_requests();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].timeout_ms, Some(1_500));

    let zero_timeout = HostFetchRequest {
        timeout_ms: Some(0),
        ..get_req("https://api.media-catalog.test/small")
    };
    assert!(matches!(
        execute_guarded_fetch(&bridge, &zero_timeout, &policy),
        Err(PluginError::ResourceCapExceeded(_))
    ));

    assert!(matches!(
        execute_guarded_fetch(&bridge, &get_req("https://api.media-catalog.test/huge"), &policy),
        Err(PluginError::ResourceCapExceeded(_))
    ));

    assert!(matches!(
        execute_guarded_fetch(&bridge, &get_req("https://api.media-catalog.test/slow"), &policy),
        Err(PluginError::Timeout { timeout_ms: 1_500 })
    ));
}

fn build_host_fetch_wat(req_json: &str) -> String {
    let req_escaped = req_json.replace('\\', "\\\\").replace('"', "\\\"");
    let req_len = req_json.len();
    let result_json = r#"{"mode":"streams_feed","streams":[{"url":"https://cdn.media-catalog.test/live.m3u8","protocol":"hls","title":"Fetched"}],"total":1,"offset":0}"#;
    let res_escaped = result_json.replace('\\', "\\\\").replace('"', "\\\"");
    let res_len = result_json.len();

    format!(
        r#"(module
  (import "tvos" "host_fetch" (func $host_fetch (param i32 i32 i32 i32) (result i32)))
  (import "tvos" "emit_result" (func $emit_result (param i32 i32) (result i32)))
  (memory (export "memory") 1)
  (data (i32.const 1024) "{req_escaped}")
  (data (i32.const 2048) "{res_escaped}")
  (func (export "tvos_run") (result i32)
    (local $n i32)
    (local.set $n (call $host_fetch (i32.const 1024) (i32.const {req_len}) (i32.const 4096) (i32.const 4096)))
    (if (i32.lt_s (local.get $n) (i32.const 0))
      (then (return (local.get $n)))
    )
    (call $emit_result (i32.const 2048) (i32.const {res_len}))
  )
)"#
    )
}

#[test]
fn wasm_sandbox_wires_host_fetch_and_enforces_policy() {
    let bridge = Arc::new(MockHostFetchBridge::new());
    bridge.insert_response(
        "https://api.media-catalog.test/v1/feed",
        HostFetchResponse {
            status: 200,
            headers: BTreeMap::new(),
            body: r#"{"ok":true}"#.to_owned(),
        },
    );

    let sandbox = WasmPluginSandbox::new(WasmSandboxConfig::default()).expect("sandbox");
    let policy = HostFetchPolicy::for_hosts(["api.media-catalog.test"]);

    let allowed_wat =
        build_host_fetch_wat(r#"{"method":"GET","url":"https://api.media-catalog.test/v1/feed"}"#);
    let (batch, fuel) = sandbox
        .execute_module_with_fetch(
            allowed_wat.as_bytes(),
            &PluginQuery::probe(ZeroUiMode::StreamsFeed),
            Some(bridge.clone()),
            Some(policy.clone()),
        )
        .expect("allowed host_fetch succeeds");
    assert_eq!(batch.streams.len(), 1);
    assert!(fuel > 0);
    assert_eq!(bridge.recorded_requests().len(), 1);

    let ssrf_wat =
        build_host_fetch_wat(r#"{"method":"GET","url":"http://169.254.169.254/latest/meta-data/"}"#);
    let err = sandbox
        .execute_module_with_fetch(
            ssrf_wat.as_bytes(),
            &PluginQuery::probe(ZeroUiMode::StreamsFeed),
            Some(bridge.clone()),
            Some(policy),
        )
        .expect_err("SSRF host_fetch must fail");
    assert!(matches!(err, PluginError::ProbeFailed(_)));
    assert_eq!(
        bridge.recorded_requests().len(),
        1,
        "denied SSRF request must never reach bridge"
    );
}

#[test]
fn plugin_registry_registers_lists_and_invokes_with_allowed_hosts() {
    let bridge = Arc::new(MockHostFetchBridge::new());
    bridge.insert_response(
        "https://api.media-catalog.test/v1/feed",
        HostFetchResponse {
            status: 200,
            headers: BTreeMap::new(),
            body: r#"{"items":[]}"#.to_owned(),
        },
    );

    let mut registry = PluginRegistry::new(Some(bridge.clone()));
    let manifest = PluginManifest {
        id: "demo-media-provider".to_owned(),
        name: "Demo Media Provider".to_owned(),
        version: "0.1.0".to_owned(),
        runtime: PluginRuntimeKind::Wasm,
        modes: vec![ZeroUiMode::StreamsFeed],
        entry: None,
        max_memory_bytes: None,
        max_stack_bytes: None,
        timeout_ms: None,
        max_fuel: None,
        allowed_hosts: vec!["api.media-catalog.test".to_owned()],
    };
    let wat =
        build_host_fetch_wat(r#"{"method":"GET","url":"https://api.media-catalog.test/v1/feed"}"#);

    registry
        .register(manifest.clone(), wat.into_bytes())
        .expect("register plugin");
    assert_eq!(registry.list().len(), 1);
    assert_eq!(
        registry.get("demo-media-provider").map(|m| m.id.as_str()),
        Some("demo-media-provider")
    );
    assert!(matches!(
        registry.register(manifest, Vec::new()),
        Err(PluginError::InvalidManifest(_))
    ));

    let (batch, fuel) = registry
        .invoke("demo-media-provider", &PluginQuery::probe(ZeroUiMode::StreamsFeed))
        .expect("invoke registered plugin");
    assert_eq!(batch.streams.len(), 1);
    assert!(fuel.unwrap_or(0) > 0);
    assert_eq!(bridge.recorded_requests().len(), 1);

    assert!(matches!(
        registry.invoke("missing-plugin", &PluginQuery::probe(ZeroUiMode::StreamsFeed)),
        Err(PluginError::PluginNotFound(_))
    ));
    assert!(matches!(
        registry.invoke("demo-media-provider", &PluginQuery::probe(ZeroUiMode::VodCinema)),
        Err(PluginError::InvalidZeroUiMode(_))
    ));

    let bad_manifest = PluginManifest {
        id: "ssrf-plugin".to_owned(),
        name: "Bad Host Plugin".to_owned(),
        version: "0.1.0".to_owned(),
        runtime: PluginRuntimeKind::Wasm,
        modes: vec![ZeroUiMode::StreamsFeed],
        entry: None,
        max_memory_bytes: None,
        max_stack_bytes: None,
        timeout_ms: None,
        max_fuel: None,
        allowed_hosts: vec!["127.0.0.1".to_owned()],
    };
    assert!(matches!(
        registry.register(bad_manifest, Vec::new()),
        Err(PluginError::InvalidManifest(_))
    ));
}

#[test]
fn pi_telemetry_helpers_parse_vcgencmd_and_format_sd_notify() {
    assert_eq!(SdNotifyState::Ready.format_payload(), "READY=1");
    assert_eq!(SdNotifyState::Watchdog.format_payload(), "WATCHDOG=1");
    assert_eq!(SdNotifyState::Stopping.format_payload(), "STOPPING=1");
    assert_eq!(
        SdNotifyState::Status("ready\nignored".to_owned()).format_payload(),
        "STATUS=ready ignored"
    );
    assert!(
        !send_sd_notify(None, &SdNotifyState::Ready).expect("no-op without socket")
    );

    let temp = parse_vcgencmd_temp("temp=54.2'C\n").expect("valid temp");
    assert!((temp - 54.2).abs() < 0.01);
    assert!(parse_vcgencmd_temp("bogus").is_err());

    let flags = parse_vcgencmd_throttled("throttled=0x50005\n").expect("valid throttled mask");
    assert!(flags.under_voltage_now);
    assert!(!flags.freq_capped_now);
    assert!(flags.throttled_now);
    assert!(flags.under_voltage_occurred);
    assert!(flags.throttled_occurred);
    assert!(parse_vcgencmd_throttled("throttled=not_hex").is_err());

    let hz = parse_vcgencmd_clock("frequency(48)=1400000000\n").expect("valid arm clock");
    assert_eq!(hz, 1_400_000_000);
    assert!(parse_vcgencmd_clock("invalid").is_err());
}

#[test]
fn manifest_and_registry_reject_trailing_dot_ssrf_and_empty_allowed_hosts() {
    let mut registry = PluginRegistry::new(None);
    for bad_host in ["localhost.", "nas.local.", ".", "*."] {
        let manifest = PluginManifest {
            id: "trailing-dot-plugin".to_owned(),
            name: "Trailing Dot Plugin".to_owned(),
            version: "0.1.0".to_owned(),
            runtime: PluginRuntimeKind::Wasm,
            modes: vec![ZeroUiMode::StreamsFeed],
            entry: None,
            max_memory_bytes: None,
            max_stack_bytes: None,
            timeout_ms: None,
            max_fuel: None,
            allowed_hosts: vec![bad_host.to_owned()],
        };
        assert!(
            matches!(
                validate_manifest_struct(&manifest),
                Err(PluginError::InvalidManifest(_))
            ),
            "expected validate_manifest_struct to reject `{bad_host}`"
        );
        assert!(
            matches!(
                registry.register(manifest, Vec::new()),
                Err(PluginError::InvalidManifest(_))
            ),
            "expected PluginRegistry::register to reject `{bad_host}`"
        );
    }
}
