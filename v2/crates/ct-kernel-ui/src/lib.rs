//! Contract verification harness for Kernel <-> UI boundaries (`ct-kernel-ui`).

use std::fs;
use std::path::{Path, PathBuf};

use contracts::common::{DeviceId, PlaybackGen};
use contracts::display::UiFrame;
use contracts::kernel::{
    AudioControlCmd, ClientCommand, CoreEvent, KernelProtocol, KERNEL_PROTOCOL_VERSION,
};
use contracts::os::OsEvent;
use contracts::provider::{MediaItem, ProviderError};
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

fn read_fixture_raw(dir: &Path, name: &str) -> Result<String, String> {
    let path = dir.join(name);
    fs::read_to_string(&path)
        .map_err(|err| format!("failed to read fixture {}: {err}", path.display()))
}

fn contains_gen_field(value: &Value) -> bool {
    match value {
        Value::Object(map) => {
            map.contains_key("gen")
                || map.contains_key("expected_gen")
                || map.values().any(contains_gen_field)
        }
        Value::Array(items) => items.iter().any(contains_gen_field),
        _ => false,
    }
}

fn verify_round_trip_value(
    name: &str,
    raw: &str,
    actual: Value,
) -> Result<(), String> {
    let expected: Value = serde_json::from_str(raw)
        .map_err(|err| format!("fixture {name} is not valid JSON: {err}"))?;
    if actual != expected {
        return Err(format!("fixture {name} JSON round-trip mismatch"));
    }
    Ok(())
}

macro_rules! verify_json_fixture {
    ($dir:expr, $name:expr, $ty:ty) => {{
        let raw = read_fixture_raw($dir, $name)?;
        let parsed: $ty = serde_json::from_str(&raw)
            .map_err(|err| format!("fixture {} failed to deserialize: {err}", $name))?;
        let actual = serde_json::to_value(&parsed)
            .map_err(|err| format!("fixture {} failed to re-serialize: {err}", $name))?;
        verify_round_trip_value($name, &raw, actual)
    }};
}

fn verify_ui_frame_fixture(dir: &Path, name: &str) -> Result<(), String> {
    let raw = read_fixture_raw(dir, name)?;
    let frame: UiFrame = serde_json::from_str(&raw)
        .map_err(|err| format!("fixture {name} failed to deserialize: {err}"))?;
    let encoded = serde_json::to_string(&frame)
        .map_err(|err| format!("fixture {name} failed to re-serialize: {err}"))?;
    let reparsed: UiFrame = serde_json::from_str(&encoded)
        .map_err(|err| format!("fixture {name} failed to re-parse: {err}"))?;
    if reparsed != frame {
        return Err(format!("fixture {name} round-trip mismatch"));
    }
    Ok(())
}

/// Verifies that `KernelProtocol::v1()` matches `KERNEL_PROTOCOL_VERSION` (`1`)
/// and survives JSON serialization round-trip.
pub fn verify_protocol_v1() -> Result<(), String> {
    let protocol = KernelProtocol::v1();
    if protocol.version != KERNEL_PROTOCOL_VERSION || protocol.version != 1 {
        return Err(format!(
            "unexpected protocol version: got {}, expected {} (1)",
            protocol.version, KERNEL_PROTOCOL_VERSION
        ));
    }

    let encoded = serde_json::to_value(protocol)
        .map_err(|err| format!("failed to serialize KernelProtocol::v1: {err}"))?;
    let decoded: KernelProtocol = serde_json::from_value(encoded)
        .map_err(|err| format!("failed to deserialize KernelProtocol::v1: {err}"))?;
    if decoded != protocol {
        return Err("KernelProtocol::v1 JSON round-trip mismatch".to_string());
    }
    Ok(())
}

/// Verifies that `ClientCommand::AudioControl` variants are exempt from
/// `PlaybackGen` fencing while playback commands retain `expected_gen`.
pub fn verify_audio_control_ungated() -> Result<(), String> {
    let stop = ClientCommand::Stop {
        expected_gen: PlaybackGen(1),
    };
    let stop_json = serde_json::to_value(&stop)
        .map_err(|err| format!("failed to serialize ClientCommand::Stop: {err}"))?;
    if stop_json
        .get("Stop")
        .and_then(|v| v.get("expected_gen"))
        .and_then(Value::as_u64)
        != Some(1)
    {
        return Err("ClientCommand::Stop must carry expected_gen".to_string());
    }

    let audio_cmds = [
        ClientCommand::AudioControl(AudioControlCmd::SetVolume { level_pct: 50 }),
        ClientCommand::AudioControl(AudioControlCmd::SetMute { muted: true }),
        ClientCommand::AudioControl(AudioControlCmd::SelectDevice {
            device_id: DeviceId("hdmi-0".to_string()),
        }),
    ];

    for cmd in &audio_cmds {
        let json = serde_json::to_value(cmd)
            .map_err(|err| format!("failed to serialize AudioControl command: {err}"))?;
        if contains_gen_field(&json) {
            return Err(format!(
                "AudioControl command must not carry gen/expected_gen fields: {json}"
            ));
        }
    }
    Ok(())
}

/// Verifies that all six golden contract fixtures exist and round-trip cleanly
/// against the Rust `contracts` types.
pub fn verify_golden_fixtures_parity() -> Result<(), String> {
    let dir = fixtures_dir();
    verify_ui_frame_fixture(&dir, "ui_frame.json")?;
    verify_json_fixture!(&dir, "os_event.json", Vec<OsEvent>)?;
    verify_json_fixture!(&dir, "client_command.json", Vec<ClientCommand>)?;
    verify_json_fixture!(&dir, "core_event.json", Vec<CoreEvent>)?;
    verify_json_fixture!(&dir, "provider_error.json", Vec<ProviderError>)?;
    verify_json_fixture!(&dir, "media_item.json", Vec<MediaItem>)?;
    Ok(())
}
