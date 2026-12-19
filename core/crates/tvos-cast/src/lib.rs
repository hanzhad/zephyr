//! `tvos-cast` — Embedded C cast receivers (AirPlay/RAOP, Miracast/MS-MICE, Moonlight/Sunshine)
//! and `CastReceiverManager` implementing `tvos_protocol::CastBridge`.

pub mod airplay;
mod ffi;
pub mod manager;
pub mod miracast;
pub mod moonlight;

pub use airplay::{
    AirplayError, AirplayMode, AirplayReceiver, AirplayRelay, AirplayRtspOutcome,
    AirplayRtspRequest, AirplayState,
};
pub use manager::{
    AudioPauseCallback, CastManagerConfig, CastReceiverManager, CastStateCallback,
    NalFrameCallback,
};
pub use miracast::{
    MiceCommand, MiceFramer, MiceSourceReady, MiracastError, MiracastReceiver, RtpPushResult,
    RtpReorderBuffer, RtspSink, build_edid_1080p60, build_wsc_vendor_extension, format_edid_wfd,
};
pub use moonlight::{
    MoonlightError, MoonlightFrame, MoonlightIdrRequest, MoonlightReceiver, MoonlightStats,
};
pub use tvos_protocol::{CastBridge, CastBridgeError, CastReceiverKind, CastStateSnapshot};
