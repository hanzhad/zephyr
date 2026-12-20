//! `tvos-cast` — Embedded C cast receivers (AirPlay/RAOP, Miracast/MS-MICE, Moonlight/Sunshine)
//! and `CastReceiverManager` implementing `tvos_protocol::CastBridge`.

pub mod airplay;
mod ffi;
pub mod manager;
pub mod miracast;
pub mod moonlight;

pub use airplay::{
    AirplayError, AirplayMdnsConfig, AirplayMode, AirplayReceiver, AirplayRelay,
    AirplayRtspOutcome, AirplayRtspRequest, AirplayState, AirplayTransportHandle, CastDecoderSink,
    CastMediaStream, MdnsServiceRecord, build_airplay_mdns_records, spawn_airplay_listener,
};
pub use manager::{
    AudioPauseCallback, CastManagerConfig, CastReceiverManager, CastStateCallback,
    NalFrameCallback,
};
pub use miracast::{
    MiceCommand, MiceFramer, MiceSourceReady, MiracastError, MiracastReceiver,
    MiracastTransportHandle, RtpPushResult, RtpReorderBuffer, RtspSink, WpaP2pEvent,
    WpaP2pGoConfig, build_edid_1080p60, build_wpa_cli_p2p_go_commands, build_wsc_vendor_extension,
    format_edid_wfd, parse_wpa_p2p_event, spawn_miracast_rtsp_listener,
};
pub use moonlight::{
    MoonlightError, MoonlightFrame, MoonlightIdrRequest, MoonlightReceiver, MoonlightStats,
};
pub use tvos_protocol::{CastBridge, CastBridgeError, CastReceiverKind, CastStateSnapshot};
