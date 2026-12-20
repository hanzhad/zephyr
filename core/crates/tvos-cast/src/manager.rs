use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use tvos_protocol::{CastBridge, CastBridgeError, CastOwner, CastReceiverKind, CastStateSnapshot};

use crate::airplay::{
    AirplayMdnsConfig, AirplayMode, AirplayReceiver, AirplayRtspOutcome, AirplayTransportHandle,
    CastDecoderSink, spawn_airplay_listener,
};
use crate::miracast::{
    MiceCommand, MiracastReceiver, MiracastTransportHandle, RtpPushResult,
    spawn_miracast_rtsp_listener,
};
use crate::moonlight::{MoonlightFrame, MoonlightReceiver};

pub type NalFrameCallback = Arc<dyn Fn(&[u8], CastReceiverKind) + Send + Sync>;
pub type CastStateCallback = Arc<dyn Fn(&CastStateSnapshot) + Send + Sync>;
pub type AudioPauseCallback = Arc<dyn Fn() + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CastManagerConfig {
    pub airplay_pin_required: bool,
    pub airplay_pin_seed: u32,
    pub miracast_rtp_port: u16,
    pub default_device_name: String,
}

impl Default for CastManagerConfig {
    fn default() -> Self {
        Self {
            airplay_pin_required: false,
            airplay_pin_seed: 1234,
            miracast_rtp_port: 19000,
            default_device_name: "TVOS Stick".to_owned(),
        }
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn owner_for_kind(kind: CastReceiverKind) -> CastOwner {
    match kind {
        CastReceiverKind::Airplay => CastOwner::Airplay,
        CastReceiverKind::Miracast | CastReceiverKind::Moonlight => CastOwner::Miracast,
    }
}

enum ActiveTransport { Airplay(AirplayTransportHandle), Miracast(MiracastTransportHandle) }

struct ManagerState {
    active_kind: Option<CastReceiverKind>,
    active_transport: Option<ActiveTransport>,
    snapshot: CastStateSnapshot,
    airplay: AirplayReceiver,
    miracast: MiracastReceiver,
    moonlight: MoonlightReceiver,
    decoder_sink: Option<Arc<dyn CastDecoderSink>>,
    on_nal_frame: Option<NalFrameCallback>,
    on_state_change: Option<CastStateCallback>,
    on_pause_playback: Option<AudioPauseCallback>,
}

/// Unified cast receiver coordinator implementing `tvos_protocol::CastBridge` with strict
/// mutual exclusion across `AirPlay`, `Miracast`, and `Moonlight`.
pub struct CastReceiverManager {
    config: CastManagerConfig,
    inner: Mutex<ManagerState>,
}

impl CastReceiverManager {
    pub fn new(config: CastManagerConfig) -> Self {
        let airplay = AirplayReceiver::new(config.airplay_pin_seed, config.airplay_pin_required);
        let miracast = MiracastReceiver::new(config.miracast_rtp_port);
        let moonlight = MoonlightReceiver::new();
        Self {
            config,
            inner: Mutex::new(ManagerState {
                active_kind: None,
                active_transport: None,
                snapshot: CastStateSnapshot {
                    owner: CastOwner::Shell,
                    device_name: None,
                    pin_code: None,
                    app_name: None,
                    since_ms: 0,
                },
                airplay,
                miracast,
                moonlight,
                decoder_sink: None,
                on_nal_frame: None,
                on_state_change: None,
                on_pause_playback: None,
            }),
        }
    }

    pub fn set_decoder_sink(&self, sink: Arc<dyn CastDecoderSink>) {
        if let Ok(mut g) = self.inner.lock() { g.decoder_sink = Some(sink); }
    }

    pub fn active_transport_addr(&self) -> Option<SocketAddr> {
        self.inner.lock().ok()?.active_transport.as_ref().map(|t| match t {
            ActiveTransport::Airplay(h) => h.local_addr(),
            ActiveTransport::Miracast(h) => h.local_addr(),
        })
    }

    fn reset_active_locked(&self, g: &mut ManagerState) -> Option<(Option<Arc<dyn CastDecoderSink>>, CastReceiverKind)> {
        g.active_kind.take().map(|prev| {
            let _ = g.active_transport.take();
            match prev {
                CastReceiverKind::Airplay => g.airplay.reset(self.config.airplay_pin_seed, self.config.airplay_pin_required),
                CastReceiverKind::Miracast => { g.miracast.rtsp.teardown(); g.miracast.reset(); }
                CastReceiverKind::Moonlight => g.moonlight.reset(),
            }
            (g.decoder_sink.clone(), prev)
        })
    }

    fn reset_shell_if_idle(&self) {
        let cb = {
            let Ok(mut g) = self.inner.lock() else { return; };
            if g.active_kind.is_some() { return; }
            let snap = CastStateSnapshot { owner: CastOwner::Shell, device_name: None, pin_code: None, app_name: None, since_ms: now_ms() };
            g.snapshot = snap.clone();
            g.on_state_change.clone().map(|f| (f, snap))
        };
        if let Some((f, snap)) = cb { f(&snap); }
    }

    fn preempt_for_transport(&self) -> Result<(Option<Arc<dyn CastDecoderSink>>, bool), CastBridgeError> {
        let (sink, preempted) = {
            let mut g = self.inner.lock().map_err(|_| CastBridgeError::Failed("cast lock poisoned".into()))?;
            let p = self.reset_active_locked(&mut g);
            (g.decoder_sink.clone(), p)
        };
        let was_preempted = preempted.is_some();
        if let Some((Some(s), prev)) = preempted { s.on_stream_stopped(prev); }
        Ok((sink, was_preempted))
    }

    fn commit_transport(&self, kind: CastReceiverKind, t: ActiveTransport, addr: SocketAddr) -> Result<SocketAddr, CastBridgeError> {
        let (preempted, snap, cb) = {
            let mut g = self.inner.lock().map_err(|_| CastBridgeError::Failed("cast lock poisoned".into()))?;
            let preempted = self.reset_active_locked(&mut g);
            let (device_name, pin_code) = match kind {
                CastReceiverKind::Airplay => (Some(self.config.default_device_name.clone()), g.airplay.is_pin_required().then(|| g.airplay.pin())),
                _ => (Some(g.miracast.peer_name.clone().unwrap_or_else(|| "Miracast PC".into())), None),
            };
            let snap = CastStateSnapshot { owner: owner_for_kind(kind), device_name, pin_code, app_name: None, since_ms: now_ms() };
            g.active_kind = Some(kind);
            g.active_transport = Some(t);
            g.snapshot = snap.clone();
            (preempted, snap, g.on_state_change.clone())
        };
        if let Some((Some(s), prev)) = preempted { s.on_stream_stopped(prev); }
        if let Some(cb) = cb { cb(&snap); }
        Ok(addr)
    }

    pub async fn start_airplay_transport(&self, bind: SocketAddr, mdns: AirplayMdnsConfig) -> Result<SocketAddr, CastBridgeError> {
        let (sink, preempted) = self.preempt_for_transport()?;
        let rx = Arc::new(Mutex::new(AirplayReceiver::new(self.config.airplay_pin_seed, self.config.airplay_pin_required)));
        let h = match spawn_airplay_listener(bind, rx, mdns, sink).await {
            Ok(h) => h,
            Err(e) => {
                if preempted { self.reset_shell_if_idle(); }
                return Err(CastBridgeError::Failed(e.to_string()));
            }
        };
        let addr = h.local_addr();
        self.commit_transport(CastReceiverKind::Airplay, ActiveTransport::Airplay(h), addr)
    }

    pub async fn start_miracast_transport(&self, bind: SocketAddr) -> Result<SocketAddr, CastBridgeError> {
        let (sink, preempted) = self.preempt_for_transport()?;
        let rx = Arc::new(Mutex::new(MiracastReceiver::new(self.config.miracast_rtp_port)));
        let h = match spawn_miracast_rtsp_listener(bind, rx, sink).await {
            Ok(h) => h,
            Err(e) => {
                if preempted { self.reset_shell_if_idle(); }
                return Err(CastBridgeError::Failed(e.to_string()));
            }
        };
        let addr = h.local_addr();
        self.commit_transport(CastReceiverKind::Miracast, ActiveTransport::Miracast(h), addr)
    }

    pub fn set_nal_frame_callback(&self, cb: NalFrameCallback) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.on_nal_frame = Some(cb);
        }
    }

    pub fn set_state_callback(&self, cb: CastStateCallback) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.on_state_change = Some(cb);
        }
    }

    pub fn set_audio_pause_callback(&self, cb: AudioPauseCallback) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.on_pause_playback = Some(cb);
        }
    }

    pub fn active_receiver(&self) -> Option<CastReceiverKind> {
        self.inner.lock().ok().and_then(|g| g.active_kind)
    }

    pub fn airplay_pin(&self) -> Option<String> {
        let guard = self.inner.lock().ok()?;
        if guard.airplay.is_pin_required() {
            Some(guard.airplay.pin())
        } else {
            None
        }
    }

    pub fn feed_airplay_rtsp(&self, data: &[u8]) -> Result<Option<AirplayRtspOutcome>, CastBridgeError> {
        let mut state_cb: Option<(CastStateCallback, CastStateSnapshot)> = None;
        let mut pause_cb: Option<AudioPauseCallback> = None;

        let outcome = {
            let mut guard = self
                .inner
                .lock()
                .map_err(|_| CastBridgeError::Failed("cast lock poisoned".into()))?;
            if let Some(active) = guard.active_kind
                && active != CastReceiverKind::Airplay
            {
                return Err(CastBridgeError::Busy {
                    active: owner_for_kind(active),
                });
            }

            let res = guard
                .airplay
                .feed_rtsp(data)
                .map_err(|e| CastBridgeError::Failed(e.to_string()))?;

            if let Some(ref out) = res {
                if out.should_pause_playback {
                    pause_cb = guard.on_pause_playback.clone();
                } else if out.should_take_display_handoff && guard.active_kind.is_none() {
                    let pin_code = if guard.airplay.is_pin_required() {
                        Some(guard.airplay.pin())
                    } else {
                        None
                    };
                    let snap = CastStateSnapshot {
                        owner: CastOwner::Airplay,
                        device_name: Some(self.config.default_device_name.clone()),
                        pin_code,
                        app_name: None,
                        since_ms: now_ms(),
                    };
                    guard.active_kind = Some(CastReceiverKind::Airplay);
                    guard.snapshot = snap.clone();
                    if let Some(cb) = guard.on_state_change.clone() {
                        state_cb = Some((cb, snap));
                    }
                } else if out.mode == AirplayMode::None
                    && guard.active_kind == Some(CastReceiverKind::Airplay)
                {
                    let snap = CastStateSnapshot {
                        owner: CastOwner::Shell,
                        device_name: None,
                        pin_code: None,
                        app_name: None,
                        since_ms: now_ms(),
                    };
                    guard.active_kind = None;
                    guard.snapshot = snap.clone();
                    if let Some(cb) = guard.on_state_change.clone() {
                        state_cb = Some((cb, snap));
                    }
                }
            }
            res
        };

        if let Some(cb) = pause_cb {
            cb();
        }
        if let Some((cb, snap)) = state_cb {
            cb(&snap);
        }
        Ok(outcome)
    }

    pub fn feed_airplay_h264(&self, nal_bytes: &[u8]) -> Result<(), CastBridgeError> {
        let cb = {
            let mut guard = self
                .inner
                .lock()
                .map_err(|_| CastBridgeError::Failed("cast lock poisoned".into()))?;
            if let Some(active) = guard.active_kind
                && active != CastReceiverKind::Airplay
            {
                return Err(CastBridgeError::Busy {
                    active: owner_for_kind(active),
                });
            }
            guard
                .airplay
                .feed_video_h264(nal_bytes)
                .map_err(|e| CastBridgeError::Failed(e.to_string()))?;
            guard.on_nal_frame.clone()
        };
        if let Some(cb) = cb
            && !nal_bytes.is_empty()
        {
            cb(nal_bytes, CastReceiverKind::Airplay);
        }
        Ok(())
    }

    pub fn airplay_kept_h264(&self) -> Option<Vec<u8>> {
        self.inner
            .lock()
            .ok()
            .and_then(|g| g.airplay.kept_video_h264())
    }

    pub fn feed_miracast_mice(&self, bytes: &[u8]) -> Result<Vec<MiceCommand>, CastBridgeError> {
        let mut state_cb: Option<(CastStateCallback, CastStateSnapshot)> = None;
        let cmds = {
            let mut guard = self
                .inner
                .lock()
                .map_err(|_| CastBridgeError::Failed("cast lock poisoned".into()))?;
            if let Some(active) = guard.active_kind
                && active != CastReceiverKind::Miracast
            {
                return Err(CastBridgeError::Busy {
                    active: owner_for_kind(active),
                });
            }
            let cmds = guard
                .miracast
                .feed_mice(bytes)
                .map_err(|e| CastBridgeError::Failed(e.to_string()))?;
            for cmd in &cmds {
                match cmd {
                    MiceCommand::SourceReady(sr) => {
                        if guard.miracast.rtsp.is_ended() {
                            guard.miracast.rtsp.reset();
                        }
                        let snap = CastStateSnapshot {
                            owner: CastOwner::Miracast,
                            device_name: Some(sr.friendly_name.clone()),
                            pin_code: None,
                            app_name: None,
                            since_ms: now_ms(),
                        };
                        guard.active_kind = Some(CastReceiverKind::Miracast);
                        guard.snapshot = snap.clone();
                        if let Some(cb) = guard.on_state_change.clone() {
                            state_cb = Some((cb, snap));
                        }
                    }
                    MiceCommand::StopProjection => {
                        if guard.active_kind == Some(CastReceiverKind::Miracast) {
                            let snap = CastStateSnapshot {
                                owner: CastOwner::Shell,
                                device_name: None,
                                pin_code: None,
                                app_name: None,
                                since_ms: now_ms(),
                            };
                            guard.active_kind = None;
                            guard.snapshot = snap.clone();
                            if let Some(cb) = guard.on_state_change.clone() {
                                state_cb = Some((cb, snap));
                            }
                        }
                    }
                    MiceCommand::Unknown { .. } => {}
                }
            }
            cmds
        };
        if let Some((cb, snap)) = state_cb {
            cb(&snap);
        }
        Ok(cmds)
    }

    pub fn feed_miracast_rtsp(&self, data: &[u8]) -> Result<Vec<Vec<u8>>, CastBridgeError> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| CastBridgeError::Failed("cast lock poisoned".into()))?;
        if let Some(active) = guard.active_kind
            && active != CastReceiverKind::Miracast
        {
            return Err(CastBridgeError::Busy {
                active: owner_for_kind(active),
            });
        }
        guard
            .miracast
            .rtsp
            .feed(data)
            .map_err(|e| CastBridgeError::Failed(e.to_string()))?;
        Ok(guard.miracast.rtsp.drain_outgoing())
    }

    pub fn miracast_is_playing(&self) -> bool {
        self.inner
            .lock()
            .map(|g| g.miracast.rtsp.is_playing())
            .unwrap_or(false)
    }

    pub fn feed_miracast_rtp(&self, pkt: &[u8]) -> Result<RtpPushResult, CastBridgeError> {
        let (res, cb) = {
            let mut guard = self
                .inner
                .lock()
                .map_err(|_| CastBridgeError::Failed("cast lock poisoned".into()))?;
            if let Some(active) = guard.active_kind
                && active != CastReceiverKind::Miracast
            {
                return Err(CastBridgeError::Busy {
                    active: owner_for_kind(active),
                });
            }
            let res = guard
                .miracast
                .feed_rtp_and_check_idr(pkt)
                .map_err(|e| CastBridgeError::Failed(e.to_string()))?;
            (res, guard.on_nal_frame.clone())
        };
        if let Some(cb) = cb {
            for payload in &res.payloads {
                cb(payload, CastReceiverKind::Miracast);
            }
        }
        Ok(res)
    }

    pub fn feed_moonlight_rtp(&self, pkt: &[u8]) -> Result<Vec<MoonlightFrame>, CastBridgeError> {
        let (frames, cb) = {
            let mut guard = self
                .inner
                .lock()
                .map_err(|_| CastBridgeError::Failed("cast lock poisoned".into()))?;
            if let Some(active) = guard.active_kind
                && active != CastReceiverKind::Moonlight
            {
                return Err(CastBridgeError::Busy {
                    active: owner_for_kind(active),
                });
            }
            guard
                .moonlight
                .feed_rtp(pkt)
                .map_err(|e| CastBridgeError::Failed(e.to_string()))?;
            let frames = guard.moonlight.drain_frames();
            (frames, guard.on_nal_frame.clone())
        };
        if let Some(cb) = cb {
            for frame in &frames {
                cb(&frame.annexb_data, CastReceiverKind::Moonlight);
            }
        }
        Ok(frames)
    }
}

impl Default for CastReceiverManager {
    fn default() -> Self {
        Self::new(CastManagerConfig::default())
    }
}

impl CastBridge for CastReceiverManager {
    fn start_receiver(&self, kind: CastReceiverKind) -> Result<CastStateSnapshot, CastBridgeError> {
        let (snap, state_cb) = {
            let mut guard = self
                .inner
                .lock()
                .map_err(|_| CastBridgeError::Failed("cast lock poisoned".into()))?;

            if let Some(active) = guard.active_kind
                && active != kind
            {
                return Err(CastBridgeError::Busy {
                    active: owner_for_kind(active),
                });
            }

            if guard.active_kind == Some(kind) {
                return Ok(guard.snapshot.clone());
            }

            let snap = match kind {
                CastReceiverKind::Airplay => {
                    let pin_code = if guard.airplay.is_pin_required() {
                        Some(guard.airplay.pin())
                    } else {
                        None
                    };
                    CastStateSnapshot {
                        owner: CastOwner::Airplay,
                        device_name: Some(self.config.default_device_name.clone()),
                        pin_code,
                        app_name: None,
                        since_ms: now_ms(),
                    }
                }
                CastReceiverKind::Miracast => {
                    let name = guard
                        .miracast
                        .peer_name
                        .clone()
                        .unwrap_or_else(|| "Miracast PC".to_owned());
                    CastStateSnapshot {
                        owner: CastOwner::Miracast,
                        device_name: Some(name),
                        pin_code: None,
                        app_name: None,
                        since_ms: now_ms(),
                    }
                }
                CastReceiverKind::Moonlight => CastStateSnapshot {
                    owner: CastOwner::Miracast,
                    device_name: Some("Moonlight".to_owned()),
                    pin_code: None,
                    app_name: None,
                    since_ms: now_ms(),
                },
            };

            guard.active_kind = Some(kind);
            guard.snapshot = snap.clone();
            tracing::debug!(?kind, owner = ?snap.owner, "cast receiver started");
            (snap, guard.on_state_change.clone())
        };

        if let Some(cb) = state_cb {
            cb(&snap);
        }
        Ok(snap)
    }

    fn stop_receiver(&self, kind: CastReceiverKind) -> Result<CastStateSnapshot, CastBridgeError> {
        let (snap, state_cb, sink_stop) = {
            let mut guard = self
                .inner
                .lock()
                .map_err(|_| CastBridgeError::Failed("cast lock poisoned".into()))?;

            if let Some(active) = guard.active_kind
                && active != kind
            {
                return Err(CastBridgeError::Busy {
                    active: owner_for_kind(active),
                });
            }

            let _ = guard.active_transport.take();
            match kind {
                CastReceiverKind::Airplay => {
                    let seed = self.config.airplay_pin_seed;
                    let req = self.config.airplay_pin_required;
                    guard.airplay.reset(seed, req);
                }
                CastReceiverKind::Miracast => {
                    guard.miracast.rtsp.teardown();
                    guard.miracast.reset();
                }
                CastReceiverKind::Moonlight => {
                    guard.moonlight.reset();
                }
            }

            let snap = CastStateSnapshot {
                owner: CastOwner::Shell,
                device_name: None,
                pin_code: None,
                app_name: None,
                since_ms: now_ms(),
            };
            let sink_stop = guard.active_kind.take().and_then(|_| guard.decoder_sink.clone());
            guard.snapshot = snap.clone();
            tracing::debug!(?kind, "cast receiver stopped");
            (snap, guard.on_state_change.clone(), sink_stop)
        };

        if let Some(sink) = sink_stop {
            sink.on_stream_stopped(kind);
        }

        if let Some(cb) = state_cb {
            cb(&snap);
        }
        Ok(snap)
    }

    fn cast_state(&self) -> CastStateSnapshot {
        self.inner
            .lock()
            .map(|g| g.snapshot.clone())
            .unwrap_or_default()
    }
}
