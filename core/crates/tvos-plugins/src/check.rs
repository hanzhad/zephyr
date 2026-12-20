use tvos_protocol::guard_no_secrets;

use crate::error::PluginError;
use crate::quickjs::{QuickJsPluginSandbox, QuickJsSandboxConfig};
use crate::types::{
    DEFAULT_PLUGIN_MEMORY_LIMIT_BYTES, DEFAULT_QUICKJS_TIMEOUT_MS, DEFAULT_WASM_FUEL_CAP,
    MAX_PLUGIN_STACK_LIMIT_BYTES, PluginFactBatch, PluginManifest, PluginQuery, PluginRuntimeKind,
    ZeroUiMode,
};
use crate::wasm::{WasmPluginSandbox, WasmSandboxConfig};

#[derive(Debug, Clone, PartialEq)]
pub struct PluginCheckReport {
    pub manifest: PluginManifest,
    pub probe_batches: Vec<PluginFactBatch>,
    pub fuel_consumed: Option<u64>,
}

pub enum PluginArtifact<'a> {
    QuickJs(&'a str),
    Wasm(&'a [u8]),
}

/// Parses and validates a raw JSON manifest string (`tvos check` manifest validation),
/// rejecting secret patterns, unknown/invalid `ZeroUiMode`s, and exceeded resource caps.
pub fn parse_and_validate_manifest(manifest_json: &str) -> Result<PluginManifest, PluginError> {
    let raw: serde_json::Value = serde_json::from_str(manifest_json)
        .map_err(|e| PluginError::InvalidManifest(format!("invalid JSON: {e}")))?;

    guard_no_secrets(&raw, "manifest")?;

    if let Some(modes_val) = raw.get("modes").and_then(serde_json::Value::as_array) {
        for m in modes_val {
            if serde_json::from_value::<ZeroUiMode>(m.clone()).is_err() {
                return Err(PluginError::InvalidZeroUiMode(m.to_string()));
            }
        }
    }

    let manifest: PluginManifest = serde_json::from_value(raw)
        .map_err(|e| PluginError::InvalidManifest(format!("schema mismatch: {e}")))?;
    validate_manifest_struct(&manifest)?;
    Ok(manifest)
}

pub fn validate_manifest_struct(manifest: &PluginManifest) -> Result<(), PluginError> {
    let val = serde_json::to_value(manifest)
        .map_err(|e| PluginError::InvalidManifest(format!("serialize manifest: {e}")))?;
    guard_no_secrets(&val, "manifest")?;

    if manifest.id.trim().is_empty()
        || !manifest
            .id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
    {
        return Err(PluginError::InvalidManifest(
            "plugin id must be non-empty ASCII [a-zA-Z0-9._-]".to_owned(),
        ));
    }
    if manifest.name.trim().is_empty() {
        return Err(PluginError::InvalidManifest("plugin name must not be empty".to_owned()));
    }
    if manifest.version.trim().is_empty() {
        return Err(PluginError::InvalidManifest(
            "plugin version must not be empty".to_owned(),
        ));
    }
    if manifest.modes.is_empty() {
        return Err(PluginError::InvalidZeroUiMode(
            "manifest must declare at least one ZeroUiMode".to_owned(),
        ));
    }

    if let Some(mem) = manifest.max_memory_bytes
        && (mem == 0 || mem > DEFAULT_PLUGIN_MEMORY_LIMIT_BYTES)
    {
        return Err(PluginError::ResourceCapExceeded(format!(
            "maxMemoryBytes {mem} exceeds limit {DEFAULT_PLUGIN_MEMORY_LIMIT_BYTES}"
        )));
    }
    if let Some(stack) = manifest.max_stack_bytes
        && (stack == 0 || stack > MAX_PLUGIN_STACK_LIMIT_BYTES)
    {
        return Err(PluginError::ResourceCapExceeded(format!(
            "maxStackBytes {stack} exceeds limit {MAX_PLUGIN_STACK_LIMIT_BYTES}"
        )));
    }
    if let Some(timeout) = manifest.timeout_ms
        && (timeout == 0 || timeout > DEFAULT_QUICKJS_TIMEOUT_MS)
    {
        return Err(PluginError::ResourceCapExceeded(format!(
            "timeoutMs {timeout} exceeds limit {DEFAULT_QUICKJS_TIMEOUT_MS}"
        )));
    }
    if let Some(fuel) = manifest.max_fuel
        && (fuel == 0 || fuel > DEFAULT_WASM_FUEL_CAP)
    {
        return Err(PluginError::ResourceCapExceeded(format!(
            "maxFuel {fuel} exceeds limit {DEFAULT_WASM_FUEL_CAP}"
        )));
    }
    for host in &manifest.allowed_hosts {
        crate::host_fetch::validate_allowed_host_pattern(host)?;
    }
    Ok(())
}

/// Equivalent to `tvos check`: validates manifest JSON + resource caps + secret guard,
/// then probes the plugin inside QuickJS or WASM for each declared `ZeroUiMode`.
pub fn validate_plugin_manifest_and_probe(
    manifest_json: &str,
    artifact: PluginArtifact<'_>,
) -> Result<PluginCheckReport, PluginError> {
    let manifest = parse_and_validate_manifest(manifest_json)?;

    match (manifest.runtime, artifact) {
        (PluginRuntimeKind::Quickjs, PluginArtifact::QuickJs(script)) => {
            let cfg = QuickJsSandboxConfig {
                memory_limit_bytes: manifest
                    .max_memory_bytes
                    .unwrap_or(DEFAULT_PLUGIN_MEMORY_LIMIT_BYTES),
                stack_limit_bytes: manifest
                    .max_stack_bytes
                    .unwrap_or(crate::types::DEFAULT_PLUGIN_STACK_LIMIT_BYTES),
                timeout_ms: manifest.timeout_ms.unwrap_or(DEFAULT_QUICKJS_TIMEOUT_MS),
            };
            let mut sb = QuickJsPluginSandbox::new(cfg)?;
            sb.load_script(script)?;

            let mut batches = Vec::with_capacity(manifest.modes.len());
            for &mode in &manifest.modes {
                let batch = sb.execute_query(&PluginQuery::probe(mode))?;
                validate_batch_for_mode(&batch, mode)?;
                batches.push(batch);
            }
            Ok(PluginCheckReport {
                manifest,
                probe_batches: batches,
                fuel_consumed: None,
            })
        }
        (PluginRuntimeKind::Wasm, PluginArtifact::Wasm(bytes)) => {
            let cfg = WasmSandboxConfig {
                max_fuel: manifest.max_fuel.unwrap_or(DEFAULT_WASM_FUEL_CAP),
                memory_limit_bytes: manifest
                    .max_memory_bytes
                    .unwrap_or(DEFAULT_PLUGIN_MEMORY_LIMIT_BYTES),
            };
            let sb = WasmPluginSandbox::new(cfg)?;
            let mut batches = Vec::with_capacity(manifest.modes.len());
            let mut total_fuel = 0u64;
            for &mode in &manifest.modes {
                let (batch, fuel) = sb.execute_module(bytes, &PluginQuery::probe(mode))?;
                validate_batch_for_mode(&batch, mode)?;
                total_fuel = total_fuel.saturating_add(fuel);
                batches.push(batch);
            }
            Ok(PluginCheckReport {
                manifest,
                probe_batches: batches,
                fuel_consumed: Some(total_fuel),
            })
        }
        (PluginRuntimeKind::Quickjs, PluginArtifact::Wasm(_)) => Err(PluginError::InvalidManifest(
            "manifest runtime is quickjs but WASM artifact was supplied".to_owned(),
        )),
        (PluginRuntimeKind::Wasm, PluginArtifact::QuickJs(_)) => Err(PluginError::InvalidManifest(
            "manifest runtime is wasm but QuickJS artifact was supplied".to_owned(),
        )),
    }
}

fn validate_batch_for_mode(
    batch: &PluginFactBatch,
    expected_mode: ZeroUiMode,
) -> Result<(), PluginError> {
    if batch.mode != expected_mode {
        return Err(PluginError::ProbeFailed(format!(
            "probe returned mode {:?}, expected {:?}",
            batch.mode, expected_mode
        )));
    }
    let val = serde_json::to_value(batch)
        .map_err(|e| PluginError::ProbeFailed(format!("serialize batch: {e}")))?;
    guard_no_secrets(&val, "probe.output")?;

    match expected_mode {
        ZeroUiMode::TvArchive => {
            if batch.channels.is_empty() && batch.programs.is_empty() {
                return Err(PluginError::ProbeFailed(
                    "tv_archive probe must return at least one ChannelSummary or EpgProgram"
                        .to_owned(),
                ));
            }
        }
        ZeroUiMode::VodCinema => {
            if batch.items.is_empty() {
                return Err(PluginError::ProbeFailed(
                    "vod_cinema probe must return at least one VodCatalogItem".to_owned(),
                ));
            }
        }
        ZeroUiMode::StreamsFeed => {
            if batch.streams.is_empty() {
                return Err(PluginError::ProbeFailed(
                    "streams_feed probe must return at least one StreamSpec".to_owned(),
                ));
            }
        }
    }
    Ok(())
}
