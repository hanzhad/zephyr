use crate::types::{
    CastOwner, CastStateSnapshot, ClientCommand, CommandErrorCode, PlayerSnapshot, WebAppName,
};

/// Resolves `cache://...` image URIs into decoded RGBA8888 pixels `(width, height, rgba_bytes)`
/// without coupling `tvos-scene` directly to `tvos-store`.
pub trait ImageProvider: Send + Sync {
    fn get_rgba(&self, cache_uri: &str) -> Option<(u32, u32, Vec<u8>)>;
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ArbitratorError {
    #[error("display lease already held by {holder}")]
    Busy { holder: String },
    #[error("permission denied: expected holder {expected}, got {actual}")]
    PermissionDenied { expected: String, actual: String },
    #[error("invalid display transition: {0}")]
    InvalidTransition(String),
}

/// Abstracts display ownership arbitration (`Shell`, `AirPlay`, `Miracast`, `WebApp`, `Standby`)
/// and Wi-Fi P2P coexistence checks between `tvos-arbiter`, `tvos-services`, and `tvos-core`.
pub trait DisplayArbitrator: Send + Sync {
    fn acquire_cast(
        &self,
        owner: CastOwner,
        holder: &str,
        device_name: Option<&str>,
        app_name: Option<WebAppName>,
    ) -> Result<CastStateSnapshot, ArbitratorError>;

    fn release_cast(&self, holder: &str, force: bool)
        -> Result<CastStateSnapshot, ArbitratorError>;

    fn current_state(&self) -> CastStateSnapshot;

    fn is_p2p_allowed(&self, playing: bool, hotspot_active: bool) -> bool;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CastReceiverKind {
    Airplay,
    Miracast,
    Moonlight,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CastBridgeError {
    #[error("cast receiver busy with {active:?}")]
    Busy { active: CastOwner },
    #[error("cast receiver error: {0}")]
    Failed(String),
}

/// Abstracts embedded cast receiver lifecycle (`AirPlay`, `Miracast`, `Moonlight`)
/// across `tvos-cast`, `tvos-services`, and `tvos-core`.
pub trait CastBridge: Send + Sync {
    fn start_receiver(&self, kind: CastReceiverKind) -> Result<CastStateSnapshot, CastBridgeError>;
    fn stop_receiver(&self, kind: CastReceiverKind) -> Result<CastStateSnapshot, CastBridgeError>;
    fn cast_state(&self) -> CastStateSnapshot;
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{code:?}: {message}")]
pub struct PlayerControlError {
    pub code: CommandErrorCode,
    pub message: String,
}

/// Abstracts playback control and snapshot inspection across `tvos-player` and `tvos-core`.
pub trait PlayerController: Send + Sync {
    fn snapshot(&self) -> PlayerSnapshot;
    fn execute_command(
        &self,
        cmd: &ClientCommand,
        now_ms: i64,
    ) -> Result<PlayerSnapshot, PlayerControlError>;
    fn set_paused(&self, paused: bool, now_ms: i64) -> Result<PlayerSnapshot, PlayerControlError>;
}
