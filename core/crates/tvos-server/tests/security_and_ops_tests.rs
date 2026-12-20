use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use futures_util::StreamExt;
use http_body_util::BodyExt;
use tokio::sync::broadcast;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};
use tower::ServiceExt;
use tvos_protocol::{
    AbrCap, AudioOutput, CastOwner, CastStateSnapshot, CecPowerState, ChannelSummary, ClientCommand,
    CoreEvent, LocaleCode, NavigationKey, NetworkKind, PlayerSnapshot, PreviewFrame,
    SystemStateSnapshot, TouchDeltaFrame,
};
use tvos_server::security::{
    PIN_HEADER, PinGuard, PinPolicy, SecurityConfig, SecurityError, TlsConfig, constant_time_eq,
    validate_pin_format,
};
use tvos_server::{
    BoxFuture, CoreBackend, HealthSnapshot, ServerConfig, ServerError, build_router_with_security,
    start_server_with_security,
};

struct StubBackend {
    events_tx: broadcast::Sender<CoreEvent>,
}

impl StubBackend {
    fn new() -> Self {
        let (events_tx, _) = broadcast::channel(32);
        Self { events_tx }
    }
}

impl CoreBackend for StubBackend {
    fn initial_connect_events(&self) -> Vec<CoreEvent> {
        vec![
            CoreEvent::welcome(
                PlayerSnapshot::idle(1_000),
                vec![ChannelSummary {
                    id: "ch_1".to_owned(),
                    number: 1,
                    title: "Channel 1".to_owned(),
                    logo_uri: "cache://logo/ch_1".to_owned(),
                    archive_hours: 24,
                    categories: None,
                    favourite: Some(false),
                }],
            ),
            CoreEvent::SystemState {
                system: SystemStateSnapshot {
                    lang: LocaleCode::En,
                    audio_out: AudioOutput::Hdmi,
                    cec_state: CecPowerState::On,
                    quality_cap: AbrCap::P1080,
                    favourites: Vec::new(),
                    resume_positions: BTreeMap::new(),
                    yt_keys_configured: false,
                    yt_signed_in: false,
                    yt_profiles: None,
                    active_yt_profile_id: None,
                    yt_has_channel: None,
                    sweettv_signed_in: false,
                    device_ip: "127.0.0.1".to_owned(),
                    network_kind: NetworkKind::Ethernet,
                },
            },
            CoreEvent::CastState {
                cast: CastStateSnapshot {
                    owner: CastOwner::Shell,
                    device_name: None,
                    pin_code: None,
                    app_name: None,
                    since_ms: 0,
                },
            },
        ]
    }

    fn subscribe_events(&self) -> broadcast::Receiver<CoreEvent> {
        self.events_tx.subscribe()
    }

    fn handle_command(&self, _cmd: ClientCommand) -> BoxFuture<'_, Vec<CoreEvent>> {
        Box::pin(async { Vec::new() })
    }

    fn handle_touch_delta(&self, _frame: TouchDeltaFrame) -> BoxFuture<'_, Vec<NavigationKey>> {
        Box::pin(async { Vec::new() })
    }

    fn capture_preview_frame(&self) -> BoxFuture<'_, Option<PreviewFrame>> {
        Box::pin(async { None })
    }

    fn tick_playback(&self) -> BoxFuture<'_, Option<PlayerSnapshot>> {
        Box::pin(async { None })
    }

    fn get_cache_webp(&self, _cache_uri: &str) -> Option<Vec<u8>> {
        None
    }

    fn health_info(&self) -> HealthSnapshot {
        HealthSnapshot {
            protocol_version: 1,
            cast_owner: CastOwner::Shell,
            uptime_ms: Some(42),
            cache_entries: Some(0),
        }
    }
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .expect("resolve repo root from CARGO_MANIFEST_DIR")
        .to_path_buf()
}

fn temp_test_dir(prefix: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("system clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("{prefix}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

#[test]
fn pin_format_validation_accepts_4_to_8_digits_and_rejects_invalid() {
    for valid in ["1234", "000000", "12345678"] {
        assert_eq!(validate_pin_format(valid), Ok(()), "expected valid PIN {valid}");
    }
    for invalid in ["", "123", "123456789", "12a4", " 1234", "12-34"] {
        assert!(
            matches!(validate_pin_format(invalid), Err(SecurityError::InvalidPinFormat(_))),
            "expected invalid PIN {invalid:?}"
        );
    }
}

#[test]
fn constant_time_eq_handles_equal_different_and_length_mismatch() {
    assert!(constant_time_eq(b"1234", b"1234"));
    assert!(constant_time_eq(b"", b""));
    assert!(!constant_time_eq(b"1234", b"1235"));
    assert!(!constant_time_eq(b"1234", b"12345"));
    assert!(!constant_time_eq(b"12345", b"1234"));
}

#[test]
fn pin_guard_lockout_and_session_token_lifecycle() {
    let policy = PinPolicy {
        max_failed_attempts: 3,
        lockout_duration: Duration::from_secs(60),
        session_ttl: Duration::from_secs(120),
    };
    let guard = PinGuard::new("4242", policy).expect("valid PIN guard");
    let t0 = Instant::now();

    assert_eq!(guard.verify_pin_at("client-a", "0000", t0), Err(SecurityError::InvalidPin));
    assert_eq!(guard.verify_pin_at("client-a", "1111", t0), Err(SecurityError::InvalidPin));
    assert!(!guard.is_locked_out_at("client-a", t0));

    let locked = guard.verify_pin_at("client-a", "2222", t0);
    assert!(matches!(locked, Err(SecurityError::LockedOut { retry_after_secs }) if retry_after_secs > 0));
    assert!(guard.is_locked_out_at("client-a", t0));

    // Even the correct PIN is rejected while locked out.
    let still_locked = guard.verify_pin_at("client-a", "4242", t0 + Duration::from_secs(30));
    assert!(matches!(still_locked, Err(SecurityError::LockedOut { .. })));

    // A separate client is unaffected by client-a's lockout.
    let other = guard
        .verify_pin_at("client-b", "4242", t0 + Duration::from_secs(30))
        .expect("other client authenticates");
    assert!(other.token.len() >= 32);
    assert!(guard.validate_session_token_at(&other.token, t0 + Duration::from_secs(31)));

    // After lockout expires, client-a can authenticate again.
    let session = guard
        .verify_pin_at("client-a", "4242", t0 + Duration::from_secs(61))
        .expect("client-a unlocks after lockout duration");
    assert!(guard.validate_session_token_at(&session.token, t0 + Duration::from_secs(62)));
    assert!(!guard.validate_session_token_at(&session.token, t0 + Duration::from_secs(200)));

    assert!(guard.revoke_session_token(&other.token));
    assert!(!guard.validate_session_token_at(&other.token, t0 + Duration::from_secs(32)));
}

#[test]
fn tls_config_validates_pem_files_and_rejects_missing_or_malformed() {
    let dir = temp_test_dir("zephyr-tls-test");
    let cert_path = dir.join("server.crt");
    let key_path = dir.join("server.key");

    let missing = TlsConfig {
        cert_path: cert_path.clone(),
        key_path: key_path.clone(),
    };
    assert!(matches!(missing.validate(), Err(SecurityError::InvalidTlsConfig(_))));

    std::fs::write(&cert_path, "not a pem cert").expect("write bad cert");
    std::fs::write(&key_path, "not a pem key").expect("write bad key");
    assert!(matches!(missing.validate(), Err(SecurityError::InvalidTlsConfig(_))));

    std::fs::write(
        &cert_path,
        "-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----\n",
    )
    .expect("write pem cert");
    std::fs::write(
        &key_path,
        "-----BEGIN PRIVATE KEY-----\nMIIE\n-----END PRIVATE KEY-----\n",
    )
    .expect("write pem key");
    assert_eq!(missing.validate(), Ok(()));

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn http_and_ws_enforce_pin_when_enabled_and_stay_open_when_disabled() {
    let backend: Arc<dyn CoreBackend> = Arc::new(StubBackend::new());

    // 1. Disabled PIN: endpoints remain open.
    let open_router = build_router_with_security(Arc::clone(&backend), &ServerConfig::default(), None);
    let resp = open_router
        .oneshot(Request::builder().uri("/cache/logo/ch_1").body(Body::empty()).unwrap())
        .await
        .expect("open cache request");
    assert_eq!(resp.status(), StatusCode::OK);

    // 2. Enabled PIN: unauthenticated HTTP and WS requests return 401; /health stays open.
    let policy = PinPolicy {
        max_failed_attempts: 3,
        lockout_duration: Duration::from_secs(60),
        session_ttl: Duration::from_secs(300),
    };
    let guard = Arc::new(PinGuard::new("4242", policy).expect("create pin guard"));
    let server = start_server_with_security(
        Arc::clone(&backend),
        ServerConfig {
            bind_addr: SocketAddr::from(([127, 0, 0, 1], 0)),
            playback_tick_interval: Duration::from_secs(60),
            ..Default::default()
        },
        SecurityConfig {
            pin_guard: Some(Arc::clone(&guard)),
            tls: None,
        },
    )
    .await
    .expect("start secured server");

    let protected_router =
        build_router_with_security(Arc::clone(&backend), &ServerConfig::default(), Some(guard));

    // /health stays accessible without auth.
    let health_resp = protected_router
        .clone()
        .oneshot(Request::builder().uri("/health").body(Body::empty()).unwrap())
        .await
        .expect("health request");
    assert_eq!(health_resp.status(), StatusCode::OK);

    // Unauthenticated /cache and / return 401.
    for path in ["/cache/logo/ch_1", "/"] {
        let unauth = protected_router
            .clone()
            .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
            .await
            .expect("unauth request");
        assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED, "path {path} must require auth");
    }

    // Unauthenticated WS upgrade returns HTTP 401.
    let ws_unauth = connect_async(format!("ws://{}/ws", server.local_addr())).await;
    match ws_unauth {
        Err(WsError::Http(resp)) => assert_eq!(resp.status().as_u16(), 401),
        other => panic!("expected HTTP 401 on unauthenticated WS upgrade, got {other:?}"),
    }

    // Exchange PIN at POST /auth/pin for a session token.
    let bad_auth = protected_router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/auth/pin")
                .header("content-type", "application/json")
                .header("x-forwarded-for", "192.168.1.50")
                .body(Body::from(r#"{"pin":"0000"}"#))
                .unwrap(),
        )
        .await
        .expect("bad pin auth");
    assert_eq!(bad_auth.status(), StatusCode::UNAUTHORIZED);

    let ok_auth = protected_router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/auth/pin")
                .header("content-type", "application/json")
                .header("x-forwarded-for", "192.168.1.50")
                .body(Body::from(r#"{"pin":"4242"}"#))
                .unwrap(),
        )
        .await
        .expect("good pin auth");
    assert_eq!(ok_auth.status(), StatusCode::OK);
    let body_bytes = ok_auth.into_body().collect().await.unwrap().to_bytes();
    let body_json: serde_json::Value = serde_json::from_slice(&body_bytes).expect("json body");
    let token = body_json["token"].as_str().expect("token string").to_owned();

    // Bearer token grants access to HTTP routes.
    let authed_cache = protected_router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/cache/logo/ch_1")
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .expect("authed cache");
    assert_eq!(authed_cache.status(), StatusCode::OK);

    // Direct PIN header grants access to HTTP routes.
    let pin_hdr_cache = protected_router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/cache/logo/ch_1")
                .header(PIN_HEADER, "4242")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .expect("pin header cache");
    assert_eq!(pin_hdr_cache.status(), StatusCode::OK);

    // Query token grants access to live WebSocket endpoint.
    let (mut ws_stream, _) = connect_async(format!("ws://{}/ws?token={token}", server.local_addr()))
        .await
        .expect("authenticated WS connect");
    let first_msg = ws_stream
        .next()
        .await
        .expect("welcome frame")
        .expect("ws ok");
    let Message::Text(text) = first_msg else {
        panic!("expected text welcome event");
    };
    assert!(text.contains("\"WELCOME\"") || text.contains("\"Welcome\""));

    // Repeated bad PINs from a brute-force client return 429 Too Many Requests.
    for attempt in 0..3 {
        let resp = protected_router
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/auth/pin")
                    .header("content-type", "application/json")
                    .header("x-forwarded-for", "192.168.1.99")
                    .body(Body::from(r#"{"pin":"9999"}"#))
                    .unwrap(),
            )
            .await
            .expect("brute force attempt");
        if attempt < 2 {
            assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
        } else {
            assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
        }
    }

    server.shutdown().await;
}

#[test]
fn device_scripts_and_sudoers_verify_syntax_and_security_invariants() {
    let root = repo_root();
    let wifi = root.join("device/wifi-fallback.sh");
    let ota = root.join("device/ota-update.sh");
    let sudoers = root.join("device/sudoers-tvos");

    for script in [&wifi, &ota] {
        assert!(script.is_file(), "missing script {}", script.display());
        let out = Command::new("bash")
            .arg("-n")
            .arg(script)
            .output()
            .expect("run bash -n");
        assert!(
            out.status.success(),
            "bash -n failed for {}: {}",
            script.display(),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let wifi_src = std::fs::read_to_string(&wifi).expect("read wifi-fallback.sh");
    assert!(wifi_src.contains("Zephyr-Setup"));
    assert!(wifi_src.contains("nmcli"));
    assert!(wifi_src.contains("hostapd"));

    let ota_src = std::fs::read_to_string(&ota).expect("read ota-update.sh");
    assert!(ota_src.contains("sha256sum"));
    assert!(ota_src.contains("/health"));

    let sudoers_src = std::fs::read_to_string(&sudoers).expect("read sudoers-tvos");
    assert!(sudoers_src.contains("reboot"));
    assert!(sudoers_src.contains("poweroff"));
    assert!(sudoers_src.contains("nmcli"));
    assert!(
        !sudoers_src.contains("ALL"),
        "sudoers-tvos must not grant ALL privileges"
    );
}

#[tokio::test]
async fn ota_update_script_stages_verifies_checksum_swaps_and_rolls_back_on_health_failure() {
    let root = repo_root();
    let ota = root.join("device/ota-update.sh");
    let work = temp_test_dir("zephyr-ota-test");
    let install_root = work.join("opt-zephyr");
    let releases_dir = install_root.join("releases");
    let v0_dir = releases_dir.join("v0");
    std::fs::create_dir_all(&v0_dir).expect("create v0");
    std::fs::write(v0_dir.join("version.txt"), "v0").expect("write v0");
    let current_link = install_root.join("current");
    std::os::unix::fs::symlink(&v0_dir, &current_link).expect("symlink current -> v0");

    let make_bundle = |name: &str, version: &str| -> (PathBuf, String) {
        let stage = work.join(format!("src-{name}"));
        std::fs::create_dir_all(stage.join("zephyr")).expect("stage dir");
        std::fs::write(stage.join("zephyr/version.txt"), version).expect("write version");
        let archive = work.join(format!("{name}.tar.gz"));
        let status = Command::new("tar")
            .args(["-C", stage.to_str().unwrap(), "-czf", archive.to_str().unwrap(), "zephyr"])
            .status()
            .expect("tar create");
        assert!(status.success());
        let sum_out = Command::new("sha256sum")
            .arg(&archive)
            .output()
            .expect("sha256sum");
        assert!(sum_out.status.success());
        let hex = String::from_utf8(sum_out.stdout)
            .expect("utf8 sha256")
            .split_whitespace()
            .next()
            .expect("sha256 hex")
            .to_owned();
        (archive, hex)
    };

    let (v1_archive, v1_sha) = make_bundle("v1", "v1");
    let (v2_archive, v2_sha) = make_bundle("v2", "v2");

    // 1. Bad checksum must fail and leave current pointing to v0.
    let bad_out = Command::new("bash")
        .arg(&ota)
        .arg(&v1_archive)
        .arg("0000000000000000000000000000000000000000000000000000000000000000")
        .env("INSTALL_ROOT", &install_root)
        .env("SKIP_SYSTEMCTL", "1")
        .env("HEALTH_RETRIES", "1")
        .env("HEALTH_DELAY_SECS", "0")
        .output()
        .expect("run ota bad checksum");
    assert!(!bad_out.status.success(), "bad checksum must fail");
    assert_eq!(std::fs::read_to_string(current_link.join("version.txt")).unwrap(), "v0");

    // 2. Live /health endpoint -> OTA v1 succeeds and swaps symlink atomically.
    let backend: Arc<dyn CoreBackend> = Arc::new(StubBackend::new());
    let server = start_server_with_security(
        backend,
        ServerConfig {
            bind_addr: SocketAddr::from(([127, 0, 0, 1], 0)),
            playback_tick_interval: Duration::from_secs(60),
            ..Default::default()
        },
        SecurityConfig::default(),
    )
    .await
    .expect("start health server");
    let health_url = format!("http://{}/health", server.local_addr());

    let ok_out = tokio::process::Command::new("bash")
        .arg(&ota)
        .arg(&v1_archive)
        .arg(&v1_sha)
        .env("INSTALL_ROOT", &install_root)
        .env("HEALTH_URL", &health_url)
        .env("SKIP_SYSTEMCTL", "1")
        .env("HEALTH_RETRIES", "2")
        .env("HEALTH_DELAY_SECS", "0")
        .output()
        .await
        .expect("run ota v1");
    assert!(
        ok_out.status.success(),
        "ota v1 must succeed: stdout={} stderr={}",
        String::from_utf8_lossy(&ok_out.stdout),
        String::from_utf8_lossy(&ok_out.stderr)
    );
    assert_eq!(std::fs::read_to_string(current_link.join("version.txt")).unwrap(), "v1");

    // 3. Shut down server so /health fails -> OTA v2 must fail and roll back to v1.
    server.shutdown().await;
    let rollback_out = tokio::process::Command::new("bash")
        .arg(&ota)
        .arg(&v2_archive)
        .arg(&v2_sha)
        .env("INSTALL_ROOT", &install_root)
        .env("HEALTH_URL", &health_url)
        .env("SKIP_SYSTEMCTL", "1")
        .env("HEALTH_RETRIES", "1")
        .env("HEALTH_DELAY_SECS", "0")
        .output()
        .await
        .expect("run ota v2 rollback");
    assert!(!rollback_out.status.success(), "ota v2 must fail when healthcheck fails");
    assert_eq!(
        std::fs::read_to_string(current_link.join("version.txt")).unwrap(),
        "v1",
        "current symlink must roll back to v1"
    );

    let _ = std::fs::remove_dir_all(&work);
}

#[tokio::test]
async fn start_server_with_security_refuses_plaintext_fallback_when_tls_is_configured() {
    let backend: Arc<dyn CoreBackend> = Arc::new(StubBackend::new());
    let dir = temp_test_dir("zephyr-tls-start-test");
    let cert_path = dir.join("server.crt");
    let key_path = dir.join("server.key");

    let cfg = ServerConfig {
        bind_addr: SocketAddr::from(([127, 0, 0, 1], 0)),
        playback_tick_interval: Duration::from_secs(60),
        ..Default::default()
    };

    // Missing PEM files fail TLS validation before startup.
    let invalid_res = start_server_with_security(
        Arc::clone(&backend),
        cfg.clone(),
        SecurityConfig {
            pin_guard: None,
            tls: Some(TlsConfig {
                cert_path: cert_path.clone(),
                key_path: key_path.clone(),
            }),
        },
    )
    .await;
    assert!(
        matches!(invalid_res, Err(ServerError::Security(SecurityError::InvalidTlsConfig(_)))),
        "invalid TLS config must fail validation"
    );

    // Valid PEM files must still refuse silent plaintext HTTP fallback.
    std::fs::write(
        &cert_path,
        "-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----\n",
    )
    .expect("write pem cert");
    std::fs::write(
        &key_path,
        "-----BEGIN PRIVATE KEY-----\nMIIE\n-----END PRIVATE KEY-----\n",
    )
    .expect("write pem key");

    let tls_res = start_server_with_security(
        backend,
        cfg,
        SecurityConfig {
            pin_guard: None,
            tls: Some(TlsConfig {
                cert_path,
                key_path,
            }),
        },
    )
    .await;
    match tls_res {
        Err(ServerError::Io(err)) => {
            assert_eq!(err.kind(), std::io::ErrorKind::Unsupported);
        }
        Err(other) => panic!("expected Unsupported IO error refusing plaintext fallback, got {other:?}"),
        Ok(server) => {
            server.shutdown().await;
            panic!("start_server_with_security must not silently serve plaintext HTTP when TLS is set");
        }
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn pin_protected_router_allows_unauthenticated_cors_preflight() {
    let backend: Arc<dyn CoreBackend> = Arc::new(StubBackend::new());
    let guard = Arc::new(PinGuard::new("4242", PinPolicy::default()).expect("create pin guard"));
    let router = build_router_with_security(backend, &ServerConfig::default(), Some(guard));

    let preflight = router
        .clone()
        .oneshot(
            Request::builder()
                .method("OPTIONS")
                .uri("/cache/logo/ch_1")
                .header(header::ORIGIN, "http://192.168.1.42:5173")
                .header(header::ACCESS_CONTROL_REQUEST_METHOD, "GET")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .expect("cors preflight request");
    assert_eq!(preflight.status(), StatusCode::OK);
    assert!(
        preflight
            .headers()
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .is_some(),
        "CORS preflight response must include Access-Control-Allow-Origin"
    );

    let unauth_get = router
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/cache/logo/ch_1")
                .header(header::ORIGIN, "http://192.168.1.42:5173")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .expect("unauth GET request");
    assert_eq!(unauth_get.status(), StatusCode::UNAUTHORIZED);
    assert!(
        unauth_get
            .headers()
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .is_some(),
        "401 response must still include Access-Control-Allow-Origin"
    );
}
