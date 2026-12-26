//! Acceptance tests for `ct-kernel-ui` (PR 0.6c: Kernel <-> UI contract verification harness).
//!
//! # Expected `v2/crates/ct-kernel-ui/Cargo.toml` dependencies
//! ```toml
//! [dependencies]
//! contracts = { path = "../contracts" }
//! serde_json.workspace = true
//! ```
//!
//! # Expected public API (`v2/crates/ct-kernel-ui/src/lib.rs`)
//! ```rust
//! pub fn verify_protocol_v1() -> Result<(), String>;
//! pub fn verify_audio_control_ungated() -> Result<(), String>;
//! pub fn verify_golden_fixtures_parity() -> Result<(), String>;
//! ```
//!
//! Fixtures are read offline from `v2/ui/packages/contracts-ts/fixtures/*.json`
//! relative to `CARGO_MANIFEST_DIR`.

use std::fs;
use std::path::PathBuf;

use contracts::common::{DeviceId, PlaybackGen};
use contracts::display::UiFrame;
use contracts::kernel::{
    AudioControlCmd, ClientCommand, CoreEvent, KernelProtocol, KERNEL_PROTOCOL_VERSION,
};
use contracts::os::OsEvent;
use contracts::provider::{MediaItem, ProviderError};
use ct_kernel_ui::{
    verify_audio_control_ungated, verify_golden_fixtures_parity, verify_protocol_v1,
};
use serde_json::Value;

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("ui")
        .join("packages")
        .join("contracts-ts")
        .join("fixtures")
}

fn read_fixture_json(name: &str) -> (String, Value) {
    let path = fixtures_dir().join(name);
    let raw = fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("failed to read fixture {}: {err}", path.display()));
    let value: Value = serde_json::from_str(&raw)
        .unwrap_or_else(|err| panic!("failed to parse fixture {} as JSON: {err}", path.display()));
    (raw, value)
}

fn assert_round_trip<T>(
    name: &str,
    from_str: impl FnOnce(&str) -> Result<T, serde_json::Error>,
    to_value: impl FnOnce(&T) -> Result<Value, serde_json::Error>,
) -> (T, Value) {
    let (raw, expected_value) = read_fixture_json(name);
    let parsed: T = from_str(&raw)
        .unwrap_or_else(|err| panic!("fixture {name} failed to deserialize into Rust type: {err}"));
    let round_tripped = to_value(&parsed)
        .unwrap_or_else(|err| panic!("fixture {name} failed to re-serialize to JSON: {err}"));
    assert_eq!(
        round_tripped, expected_value,
        "fixture {name} JSON round-trip mismatch"
    );
    (parsed, round_tripped)
}

#[test]
fn protocol_v1_verification_succeeds() {
    assert_eq!(verify_protocol_v1(), Ok(()));

    let protocol = KernelProtocol::v1();
    assert_eq!(protocol.version, KERNEL_PROTOCOL_VERSION);
    assert_eq!(protocol.version, 1);

    let encoded = serde_json::to_value(protocol).expect("serialize KernelProtocol");
    let decoded: KernelProtocol =
        serde_json::from_value(encoded).expect("deserialize KernelProtocol");
    assert_eq!(decoded, protocol);
}

#[test]
fn audio_control_commands_are_exempt_from_playback_gen_fencing() {
    assert_eq!(verify_audio_control_ungated(), Ok(()));

    let stop = ClientCommand::Stop {
        expected_gen: PlaybackGen(7),
    };
    let stop_json = serde_json::to_value(&stop).expect("serialize Stop");
    assert_eq!(
        stop_json
            .get("Stop")
            .and_then(|v| v.get("expected_gen"))
            .and_then(Value::as_u64),
        Some(7),
        "ClientCommand::Stop must carry expected_gen for PlaybackGen fencing"
    );

    let audio_cmds = [
        ClientCommand::AudioControl(AudioControlCmd::SetVolume { level_pct: 65 }),
        ClientCommand::AudioControl(AudioControlCmd::SetMute { muted: true }),
        ClientCommand::AudioControl(AudioControlCmd::SelectDevice {
            device_id: DeviceId("hdmi-0".to_string()),
        }),
    ];

    for cmd in &audio_cmds {
        let json = serde_json::to_value(cmd).expect("serialize AudioControl command");
        let serialized = json.to_string();
        assert!(
            !serialized.contains("\"gen\"") && !serialized.contains("\"expected_gen\""),
            "AudioControl command must be exempt from PlaybackGen fencing: {serialized}"
        );
    }
}

#[test]
fn golden_fixtures_parity_succeeds() {
    assert_eq!(verify_golden_fixtures_parity(), Ok(()));
}

#[test]
fn all_six_golden_fixtures_are_present() {
    let dir = fixtures_dir();
    for name in [
        "ui_frame.json",
        "os_event.json",
        "client_command.json",
        "core_event.json",
        "provider_error.json",
        "media_item.json",
    ] {
        let path = dir.join(name);
        assert!(path.is_file(), "missing golden fixture: {}", path.display());
    }
}

#[test]
fn fixture_ui_frame_round_trips_cleanly() {
    let (raw, _) = read_fixture_json("ui_frame.json");
    let frame: UiFrame = serde_json::from_str(&raw)
        .unwrap_or_else(|err| panic!("fixture ui_frame.json failed to deserialize: {err}"));
    let re_encoded = serde_json::to_string(&frame)
        .unwrap_or_else(|err| panic!("fixture ui_frame.json failed to re-serialize: {err}"));
    let reparsed: UiFrame = serde_json::from_str(&re_encoded)
        .unwrap_or_else(|err| panic!("fixture ui_frame.json failed to re-parse: {err}"));
    assert_eq!(reparsed, frame, "fixture ui_frame.json round-trip mismatch");
    assert_eq!(frame.frame_id, 42);
    assert_eq!(frame.surface_epoch, 3);
    assert_eq!(frame.ops.len(), 7);
}

#[test]
fn fixture_os_event_round_trips_cleanly() {
    let (events, _): (Vec<OsEvent>, Value) = assert_round_trip(
        "os_event.json",
        |s| serde_json::from_str(s),
        |v| serde_json::to_value(v),
    );
    assert_eq!(events.len(), 3);
    assert!(events
        .iter()
        .any(|e| matches!(e, OsEvent::AudioRouteLost { .. })));
    assert!(events
        .iter()
        .any(|e| matches!(e, OsEvent::AudioRouteChanged { .. })));
    assert!(events.iter().any(|e| matches!(e, OsEvent::HardwareKey(_))));
}

#[test]
fn fixture_client_command_round_trips_cleanly() {
    let (commands, raw_values): (Vec<ClientCommand>, Value) = assert_round_trip(
        "client_command.json",
        |s| serde_json::from_str(s),
        |v| serde_json::to_value(v),
    );
    assert_eq!(commands.len(), 10);
    assert!(commands.iter().any(|cmd| matches!(
        cmd,
        ClientCommand::Stop {
            expected_gen: PlaybackGen(7)
        }
    )));

    let audio_entries: Vec<&Value> = raw_values
        .as_array()
        .expect("client_command.json must be an array")
        .iter()
        .filter(|entry| entry.get("AudioControl").is_some())
        .collect();
    assert_eq!(
        audio_entries.len(),
        3,
        "client_command.json must cover SetVolume, SetMute, and SelectDevice"
    );
    for entry in audio_entries {
        let text = entry.to_string();
        assert!(
            !text.contains("\"gen\"") && !text.contains("\"expected_gen\""),
            "AudioControl fixture entry must not carry PlaybackGen fields: {text}"
        );
    }
}

#[test]
fn fixture_core_event_round_trips_cleanly() {
    let (events, _): (Vec<CoreEvent>, Value) = assert_round_trip(
        "core_event.json",
        |s| serde_json::from_str(s),
        |v| serde_json::to_value(v),
    );
    assert_eq!(events.len(), 4);
    assert!(events.iter().any(|e| matches!(e, CoreEvent::Toast { .. })));
    assert!(events
        .iter()
        .any(|e| matches!(e, CoreEvent::PlaybackState { .. })));
    assert!(events
        .iter()
        .any(|e| matches!(e, CoreEvent::AudioState { .. })));
    assert!(events
        .iter()
        .any(|e| matches!(e, CoreEvent::HardwareKey(_))));
}

#[test]
fn fixture_provider_error_round_trips_cleanly() {
    let (errors, _): (Vec<ProviderError>, Value) = assert_round_trip(
        "provider_error.json",
        |s| serde_json::from_str(s),
        |v| serde_json::to_value(v),
    );
    assert_eq!(errors.len(), 7);
    assert!(errors
        .iter()
        .any(|e| matches!(e, ProviderError::DrmUnsupported { .. })));
    assert!(errors
        .iter()
        .any(|e| matches!(e, ProviderError::AuthRequired { .. })));
    assert!(errors
        .iter()
        .any(|e| matches!(e, ProviderError::VaultLocked { .. })));
    assert!(errors.iter().any(|e| matches!(
        e,
        ProviderError::RateLimited {
            retry_after_sec: Some(30)
        }
    )));
    assert!(errors.iter().any(|e| matches!(
        e,
        ProviderError::RateLimited {
            retry_after_sec: None
        }
    )));
    assert!(errors
        .iter()
        .any(|e| matches!(e, ProviderError::Network { .. })));
    assert!(errors
        .iter()
        .any(|e| matches!(e, ProviderError::NotFound { .. })));
}

#[test]
fn fixture_media_item_round_trips_cleanly() {
    let (items, _): (Vec<MediaItem>, Value) = assert_round_trip(
        "media_item.json",
        |s| serde_json::from_str(s),
        |v| serde_json::to_value(v),
    );
    assert_eq!(items.len(), 2);
}