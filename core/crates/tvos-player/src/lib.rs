//! `tvos-player` — DRM/KMS master video plane, `libmpv`, `wvdecrypter`, PiP, and `DvrPlayerController`.

pub mod controller;
pub mod drm;
pub mod mpv;
pub mod plane;
pub mod playback_core;
pub mod widevine;

pub use controller::{DvrPlayerController, TickOutcome};
pub use drm::{WvDecrypter, WvError, WvMode};
pub use mpv::{MpvConfig, MpvEngine, MpvError, MpvEventKind};
pub use plane::{
    DrmVideoPlane, HeadlessPlaneBackend, KmsPlaneBackend, PipGeometry, PlaneError, PlaneMode,
};
pub use playback_core::{
    COALESCE_WINDOW_MS, FAILOVER_COOLDOWN_MS, HEALTHY_RESET_MS, HlsMaster, HlsVariant,
    LiveEdgeResetOutcome, MAX_FAILOVERS, ResolvedStream, SEEK_GRACE_MS, STALL_TIMEOUT_MS,
    STARTUP_GRACE_MS, SeekCoalescer, SeekDirection, StreamCandidate, StreamProtocol,
    ThumbnailsSpec, WatchdogAction, WatchdogDecision, WatchdogState, evaluate_live_edge_reset,
    parse_hls_master, parse_stream_link_response, parse_thumbnails_spec_for_domains,
    select_hls_variant,
};
pub use tvos_protocol::PlayerController;
