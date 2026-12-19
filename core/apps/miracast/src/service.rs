use std::sync::{Arc, Mutex};

use tvos_arbiter::DisplayStateMachine;
use tvos_cast::{CastReceiverManager, MiceCommand, MiracastReceiver, RtpPushResult};
use tvos_protocol::{
    CastBridge, CastOwner, CastReceiverKind, CastStateSnapshot, CoreEvent, DisplayArbitrator,
};

use crate::error::ServiceError;

pub type CoreEventCallback = Arc<dyn Fn(&CoreEvent) + Send + Sync>;

#[derive(Debug, Clone, PartialEq)]
pub struct MiracastRtspOutcome {
    pub outgoing: Vec<Vec<u8>>,
    pub is_playing: bool,
    pub is_ended: bool,
    pub end_reason: Option<String>,
    pub events: Vec<CoreEvent>,
}

struct MiracastInner {
    receiver: MiracastReceiver,
    active: bool,
    playing_emitted: bool,
    emitted_events: Vec<CoreEvent>,
    on_event: Option<CoreEventCallback>,
}

/// Coordinates `tvos-cast::MiracastReceiver` (and optional `CastBridge` / `CastReceiverManager`)
/// with `tvos-arbiter::DisplayStateMachine` (`DisplayArbitrator`), emitting `CAST_STATE` events
/// on connect, M1–M7 playback start, and teardown.
pub struct MiracastService {
    arbitrator: Arc<dyn DisplayArbitrator>,
    cast_bridge: Option<Arc<dyn CastBridge>>,
    holder_id: String,
    rtp_port: u16,
    inner: Mutex<MiracastInner>,
}

impl MiracastService {
    pub fn new(arbitrator: Arc<dyn DisplayArbitrator>, rtp_port: u16) -> Self {
        Self {
            arbitrator,
            cast_bridge: None,
            holder_id: "miracast".to_owned(),
            rtp_port,
            inner: Mutex::new(MiracastInner {
                receiver: MiracastReceiver::new(rtp_port),
                active: false,
                playing_emitted: false,
                emitted_events: Vec::new(),
                on_event: None,
            }),
        }
    }

    pub fn with_cast_bridge(
        arbitrator: Arc<dyn DisplayArbitrator>,
        cast_bridge: Arc<dyn CastBridge>,
        rtp_port: u16,
    ) -> Self {
        Self {
            arbitrator,
            cast_bridge: Some(cast_bridge),
            holder_id: "miracast".to_owned(),
            rtp_port,
            inner: Mutex::new(MiracastInner {
                receiver: MiracastReceiver::new(rtp_port),
                active: false,
                playing_emitted: false,
                emitted_events: Vec::new(),
                on_event: None,
            }),
        }
    }

    pub fn with_state_machine(
        state_machine: Arc<DisplayStateMachine>,
        cast_manager: Option<Arc<CastReceiverManager>>,
        rtp_port: u16,
    ) -> Self {
        let arbitrator: Arc<dyn DisplayArbitrator> = state_machine;
        match cast_manager {
            Some(mgr) => {
                let bridge: Arc<dyn CastBridge> = mgr;
                Self::with_cast_bridge(arbitrator, bridge, rtp_port)
            }
            None => Self::new(arbitrator, rtp_port),
        }
    }

    pub fn set_event_callback(&self, cb: CoreEventCallback) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.on_event = Some(cb);
        }
    }

    pub fn drain_events(&self) -> Vec<CoreEvent> {
        self.inner
            .lock()
            .map(|mut g| std::mem::take(&mut g.emitted_events))
            .unwrap_or_default()
    }

    pub fn current_cast_state(&self) -> CastStateSnapshot {
        self.arbitrator.current_state()
    }

    pub fn is_p2p_allowed(&self, playing: bool, hotspot_active: bool) -> bool {
        self.arbitrator.is_p2p_allowed(playing, hotspot_active)
    }

    pub fn peer_name(&self) -> Option<String> {
        self.inner
            .lock()
            .ok()
            .and_then(|g| g.receiver.peer_name.clone())
    }

    pub fn is_playing(&self) -> bool {
        self.inner
            .lock()
            .map(|g| g.receiver.rtsp.is_playing())
            .unwrap_or(false)
    }

    /// Feeds MS-MICE TCP 7250 bytes: `SourceReady` acquires display ownership and emits
    /// `CAST_STATE { owner: "miracast" }`; `StopProjection` tears down and releases to `"shell"`.
    pub fn feed_mice(&self, bytes: &[u8]) -> Result<Vec<CoreEvent>, ServiceError> {
        let cmds = {
            let mut guard = self
                .inner
                .lock()
                .map_err(|_| ServiceError::Miracast("miracast lock poisoned".into()))?;
            guard
                .receiver
                .feed_mice(bytes)
                .map_err(|e| ServiceError::Miracast(e.to_string()))?
        };

        let mut events = Vec::new();
        for cmd in cmds {
            match cmd {
                MiceCommand::SourceReady(sr) => {
                    let ev = self.acquire_display_for_source(Some(&sr.friendly_name))?;
                    events.push(ev);
                }
                MiceCommand::StopProjection => {
                    events.extend(self.teardown()?);
                }
                MiceCommand::Unknown { .. } => {}
            }
        }
        Ok(events)
    }

    /// Feeds Wi-Fi Display RTSP M1–M7 bytes, returning outgoing RTSP responses/requests and
    /// emitting `CAST_STATE` when playback begins or when teardown occurs.
    pub fn feed_rtsp(&self, bytes: &[u8]) -> Result<MiracastRtspOutcome, ServiceError> {
        let (outgoing, is_playing, is_ended, end_reason, peer_name, was_active, was_playing) = {
            let mut guard = self
                .inner
                .lock()
                .map_err(|_| ServiceError::Miracast("miracast lock poisoned".into()))?;
            guard
                .receiver
                .rtsp
                .feed(bytes)
                .map_err(|e| ServiceError::Miracast(e.to_string()))?;
            let outgoing = guard.receiver.rtsp.drain_outgoing();
            let is_playing = guard.receiver.rtsp.is_playing();
            let is_ended = guard.receiver.rtsp.is_ended();
            let end_reason = guard.receiver.rtsp.end_reason();
            let peer_name = guard.receiver.peer_name.clone();
            (
                outgoing,
                is_playing,
                is_ended,
                end_reason,
                peer_name,
                guard.active,
                guard.playing_emitted,
            )
        };

        let mut events = Vec::new();
        if is_playing && (!was_active || !was_playing) {
            let ev = self.acquire_display_for_source(peer_name.as_deref())?;
            if let Ok(mut guard) = self.inner.lock() {
                guard.playing_emitted = true;
            }
            events.push(ev);
        }
        if is_ended {
            events.extend(self.release_to_shell()?);
        }

        Ok(MiracastRtspOutcome {
            outgoing,
            is_playing,
            is_ended,
            end_reason,
            events,
        })
    }

    pub fn feed_rtp(&self, pkt: &[u8]) -> Result<(RtpPushResult, Vec<Vec<u8>>), ServiceError> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| ServiceError::Miracast("miracast lock poisoned".into()))?;
        let res = guard
            .receiver
            .feed_rtp_and_check_idr(pkt)
            .map_err(|e| ServiceError::Miracast(e.to_string()))?;
        let idr_outgoing = guard.receiver.rtsp.drain_outgoing();
        Ok((res, idr_outgoing))
    }

    pub fn teardown(&self) -> Result<Vec<CoreEvent>, ServiceError> {
        {
            let mut guard = self
                .inner
                .lock()
                .map_err(|_| ServiceError::Miracast("miracast lock poisoned".into()))?;
            guard.receiver.rtsp.teardown();
            guard.receiver = MiracastReceiver::new(self.rtp_port);
        }
        self.release_to_shell()
    }

    fn acquire_display_for_source(
        &self,
        device_name: Option<&str>,
    ) -> Result<CoreEvent, ServiceError> {
        if let Some(ref bridge) = self.cast_bridge {
            bridge.start_receiver(CastReceiverKind::Miracast)?;
        }
        let name = device_name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Miracast Source");
        let snap = self.arbitrator.acquire_cast(
            CastOwner::Miracast,
            &self.holder_id,
            Some(name),
            None,
        )?;
        let ev = CoreEvent::CastState { cast: snap };
        tracing::debug!(?ev, "miracast acquired display");
        self.record_and_notify(&ev, true);
        Ok(ev)
    }

    fn release_to_shell(&self) -> Result<Vec<CoreEvent>, ServiceError> {
        if let Some(ref bridge) = self.cast_bridge {
            let _ = bridge.stop_receiver(CastReceiverKind::Miracast);
        }
        let was_active = {
            let mut guard = self
                .inner
                .lock()
                .map_err(|_| ServiceError::Miracast("miracast lock poisoned".into()))?;
            if guard.receiver.rtsp.is_ended() {
                guard.receiver = MiracastReceiver::new(self.rtp_port);
            }
            guard.active
        };
        let snap = if was_active || self.arbitrator.current_state().owner == CastOwner::Miracast {
            self.arbitrator.release_cast(&self.holder_id, false)?
        } else {
            self.arbitrator.current_state()
        };

        let mut events = Vec::new();
        if was_active {
            let ev = CoreEvent::CastState { cast: snap };
            self.record_and_notify(&ev, false);
            events.push(ev);
        }
        Ok(events)
    }

    fn record_and_notify(&self, ev: &CoreEvent, active: bool) {
        let cb = if let Ok(mut guard) = self.inner.lock() {
            guard.active = active;
            if !active {
                guard.playing_emitted = false;
            }
            guard.emitted_events.push(ev.clone());
            guard.on_event.clone()
        } else {
            None
        };
        if let Some(cb) = cb {
            cb(ev);
        }
    }
}
