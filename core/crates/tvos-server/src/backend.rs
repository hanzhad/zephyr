use std::future::Future;
use std::pin::Pin;

use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;
use tvos_protocol::{
    CastOwner, ClientCommand, CoreEvent, NavigationKey, PlayerSnapshot, PreviewFrame,
    TouchDeltaFrame,
};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthSnapshot {
    pub protocol_version: u8,
    pub cast_owner: CastOwner,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uptime_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_entries: Option<usize>,
}

impl Default for HealthSnapshot {
    fn default() -> Self {
        Self {
            protocol_version: 1,
            cast_owner: CastOwner::Shell,
            uptime_ms: None,
            cache_entries: None,
        }
    }
}

/// Core runtime interface consumed by `tvos-server` HTTP and WebSocket handlers.
pub trait CoreBackend: Send + Sync {
    /// Returns the ordered startup snapshot events emitted on WebSocket connect:
    /// `WELCOME`, `SYSTEM_STATE`, `CAST_STATE`, `QUICK_RESUME_LIST`, `ONBOARDING_STATE`,
    /// followed by initial `EPG_SLICE`s.
    fn initial_connect_events(&self) -> Vec<CoreEvent>;

    /// Subscribes to live `CoreEvent` broadcasts from the core runtime.
    fn subscribe_events(&self) -> broadcast::Receiver<CoreEvent>;

    /// Executes a parsed `ClientCommand` (excluding client-local `SET_PREVIEW_STREAM` state,
    /// though implementations may still observe it). Returns any events intended only for
    /// the originating client (e.g. `COMMAND_ERROR`).
    fn handle_command(&self, cmd: ClientCommand) -> BoxFuture<'_, Vec<CoreEvent>>;

    /// Processes a decoded 6-byte `0x01` `TOUCH_DELTA` frame, updating the virtual pointer
    /// overlay and emitting any discrete `KEY_INPUT` navigation keys.
    fn handle_touch_delta(&self, frame: TouchDeltaFrame) -> BoxFuture<'_, Vec<NavigationKey>>;

    /// Captures a `640x360` UI-only JPEG preview frame (`0x02`) with `drm_masked = player.drmProtected`.
    fn capture_preview_frame(&self) -> BoxFuture<'_, Option<PreviewFrame>>;

    /// Periodic 5000 ms playback tick; broadcasts `PLAYER_STATE` when `player.mode != Idle`.
    fn tick_playback(&self) -> BoxFuture<'_, Option<PlayerSnapshot>>;

    /// Looks up cached WebP bytes by `cache://...` URI (from `tvos-store::RamStore`).
    fn get_cache_webp(&self, cache_uri: &str) -> Option<Vec<u8>>;

    /// Stores cached image bytes by `cache://...` URI.
    fn put_cache_webp(&self, _cache_uri: &str, _bytes: Vec<u8>) {}

    /// Returns allowlisted hostnames for `/cache/img?url=...`.
    fn image_proxy_allowlist(&self) -> Vec<String> {
        Vec::new()
    }

    /// Returns lightweight health metadata for `GET /health`.
    fn health_info(&self) -> HealthSnapshot;
}
