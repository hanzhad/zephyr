use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use tvos_protocol::{ChannelSummary, EpgProgram, VodCatalogItem};

pub const DEFAULT_PLUGIN_MEMORY_LIMIT_BYTES: usize = 16 * 1024 * 1024;
pub const DEFAULT_PLUGIN_STACK_LIMIT_BYTES: usize = 512 * 1024;
pub const MAX_PLUGIN_STACK_LIMIT_BYTES: usize = 2 * 1024 * 1024;
pub const DEFAULT_QUICKJS_TIMEOUT_MS: u64 = 500;
pub const DEFAULT_WASM_FUEL_CAP: u64 = 1_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ZeroUiMode {
    #[serde(alias = "tvArchive", alias = "TvArchive")]
    TvArchive,
    #[serde(alias = "vodCinema", alias = "VodCinema")]
    VodCinema,
    #[serde(alias = "streamsFeed", alias = "StreamsFeed")]
    StreamsFeed,
}

impl ZeroUiMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TvArchive => "tv_archive",
            Self::VodCinema => "vod_cinema",
            Self::StreamsFeed => "streams_feed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginRuntimeKind {
    Quickjs,
    Wasm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StreamProtocolKind {
    Hls,
    Dash,
    Mp4,
    Smooth,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleTrack {
    pub lang: String,
    pub label: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamSpec {
    pub url: String,
    pub protocol: StreamProtocolKind,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drm_license_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality_label: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subtitles: Vec<SubtitleTrack>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub runtime: PluginRuntimeKind,
    pub modes: Vec<ZeroUiMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_memory_bytes: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_stack_bytes: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_fuel: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allowed_hosts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginQuery {
    pub mode: ZeroUiMode,
    pub action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_id: Option<String>,
    #[serde(default)]
    pub offset: usize,
    #[serde(default = "default_limit")]
    pub limit: usize,
}

const fn default_limit() -> usize {
    20
}

impl PluginQuery {
    pub fn probe(mode: ZeroUiMode) -> Self {
        Self {
            mode,
            action: "probe".to_owned(),
            section: None,
            query: None,
            content_id: None,
            offset: 0,
            limit: 10,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginFactBatch {
    pub mode: ZeroUiMode,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub channels: Vec<ChannelSummary>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub programs: Vec<EpgProgram>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<VodCatalogItem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub streams: Vec<StreamSpec>,
    #[serde(default)]
    pub total: usize,
    #[serde(default)]
    pub offset: usize,
}

impl PluginFactBatch {
    pub fn is_empty(&self) -> bool {
        self.channels.is_empty()
            && self.programs.is_empty()
            && self.items.is_empty()
            && self.streams.is_empty()
    }
}
