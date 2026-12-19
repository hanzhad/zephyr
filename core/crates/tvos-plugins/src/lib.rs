//! `tvos-plugins` — Zero-UI QuickJS and WASM plugin sandbox plus Web Video Caster handoff.

pub mod check;
pub mod error;
pub mod handoff;
pub mod quickjs;
pub mod types;
pub mod wasm;

pub use check::{
    PluginArtifact, PluginCheckReport, parse_and_validate_manifest, validate_manifest_struct,
    validate_plugin_manifest_and_probe,
};
pub use error::PluginError;
pub use handoff::{
    HandoffRequest, NormalizedCastHandoff, WebVideoCasterHandoff, sanitize_headers,
    validate_stream_url,
};
pub use quickjs::{QuickJsPluginSandbox, QuickJsSandboxConfig};
pub use tvos_protocol::{ChannelSummary, CoreEvent, EpgProgram, VodCatalogItem};
pub use types::{
    DEFAULT_PLUGIN_MEMORY_LIMIT_BYTES, DEFAULT_PLUGIN_STACK_LIMIT_BYTES,
    DEFAULT_QUICKJS_TIMEOUT_MS, DEFAULT_WASM_FUEL_CAP, MAX_PLUGIN_STACK_LIMIT_BYTES,
    PluginFactBatch, PluginManifest, PluginQuery, PluginRuntimeKind, StreamProtocolKind,
    StreamSpec, SubtitleTrack, ZeroUiMode,
};
pub use wasm::{WasmPluginSandbox, WasmSandboxConfig};
