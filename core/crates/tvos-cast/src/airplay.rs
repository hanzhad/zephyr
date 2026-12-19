use std::ffi::{CStr, CString};
use std::pin::Pin;

use crate::ffi;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AirplayState {
    Idle,
    Options,
    PairSetup,
    PairVerify,
    FpSetup1,
    FpSetup2,
    Announced,
    Setup,
    Recording,
    Teardown,
    Error,
}

impl From<ffi::TvosAirplayState> for AirplayState {
    fn from(v: ffi::TvosAirplayState) -> Self {
        match v {
            ffi::TvosAirplayState::Idle => Self::Idle,
            ffi::TvosAirplayState::Options => Self::Options,
            ffi::TvosAirplayState::PairSetup => Self::PairSetup,
            ffi::TvosAirplayState::PairVerify => Self::PairVerify,
            ffi::TvosAirplayState::FpSetup1 => Self::FpSetup1,
            ffi::TvosAirplayState::FpSetup2 => Self::FpSetup2,
            ffi::TvosAirplayState::Announced => Self::Announced,
            ffi::TvosAirplayState::Setup => Self::Setup,
            ffi::TvosAirplayState::Recording => Self::Recording,
            ffi::TvosAirplayState::Teardown => Self::Teardown,
            ffi::TvosAirplayState::Error => Self::Error,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AirplayMode {
    None,
    AudioOnly,
    Mirroring,
}

impl From<ffi::TvosAirplayMode> for AirplayMode {
    fn from(v: ffi::TvosAirplayMode) -> Self {
        match v {
            ffi::TvosAirplayMode::None => Self::None,
            ffi::TvosAirplayMode::AudioOnly => Self::AudioOnly,
            ffi::TvosAirplayMode::Mirroring => Self::Mirroring,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AirplayRtspRequest {
    pub method: String,
    pub uri: String,
    pub cseq: String,
    pub content_type: String,
    pub device_id: String,
    pub content_length: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AirplayRtspOutcome {
    pub consumed: usize,
    pub request: AirplayRtspRequest,
    pub response: Vec<u8>,
    pub state: AirplayState,
    pub mode: AirplayMode,
    pub should_pause_playback: bool,
    pub should_take_display_handoff: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AirplayError {
    #[error("airplay relay allocation failed")]
    AllocationFailed,
    #[error("airplay invalid RTSP message")]
    InvalidRtsp,
    #[error("airplay PlayFair handshake failed")]
    FairPlayFailed,
    #[error("airplay PIN verification failed")]
    PinRejected,
}

/// Safe Rust wrapper around the C `tvos_airplay_relay_t` 8 MiB SPS-anchored ring buffer.
pub struct AirplayRelay {
    inner: Pin<Box<ffi::TvosAirplayRelay>>,
}

impl AirplayRelay {
    pub const KEEP_MAX: usize = ffi::TVOS_AIRPLAY_KEEP_MAX;

    pub fn new() -> Self {
        let mut inner = Box::pin(unsafe { std::mem::zeroed::<ffi::TvosAirplayRelay>() });
        unsafe {
            ffi::tvos_airplay_relay_init(inner.as_mut().get_unchecked_mut());
        }
        Self { inner }
    }

    pub fn feed(&mut self, data: &[u8]) -> Result<(), AirplayError> {
        let rc = unsafe {
            ffi::tvos_airplay_relay_feed(
                self.inner.as_mut().get_unchecked_mut(),
                data.as_ptr(),
                data.len(),
            )
        };
        if rc != 0 {
            return Err(AirplayError::AllocationFailed);
        }
        Ok(())
    }

    pub fn kept_bytes(&self) -> Option<Vec<u8>> {
        let len = unsafe {
            ffi::tvos_airplay_relay_copy_kept(&*self.inner, std::ptr::null_mut(), 0)
        };
        if len == 0 {
            return None;
        }
        let mut buf = vec![0u8; len];
        unsafe {
            ffi::tvos_airplay_relay_copy_kept(&*self.inner, buf.as_mut_ptr(), buf.len());
        }
        Some(buf)
    }

    pub fn kept_len(&self) -> usize {
        self.inner.kept_len
    }

    pub fn sps_resets(&self) -> u64 {
        self.inner.sps_resets
    }

    pub fn overflow_drops(&self) -> u64 {
        self.inner.overflow_drops
    }

    pub fn reset(&mut self) {
        unsafe {
            ffi::tvos_airplay_relay_reset(self.inner.as_mut().get_unchecked_mut());
        }
    }
}

impl Default for AirplayRelay {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for AirplayRelay {
    fn drop(&mut self) {
        unsafe {
            ffi::tvos_airplay_relay_destroy(self.inner.as_mut().get_unchecked_mut());
        }
    }
}

unsafe impl Send for AirplayRelay {}

/// AirPlay/RAOP + PlayFair receiver engine backed by `csrc/airplay_raop.c`.
pub struct AirplayReceiver {
    inner: Pin<Box<ffi::TvosAirplayRaop>>,
}

impl AirplayReceiver {
    pub fn new(pin_seed: u32, pin_required: bool) -> Self {
        let mut inner = Box::pin(unsafe { std::mem::zeroed::<ffi::TvosAirplayRaop>() });
        unsafe {
            ffi::tvos_airplay_raop_init(
                inner.as_mut().get_unchecked_mut(),
                pin_seed,
                if pin_required { 1 } else { 0 },
            );
        }
        Self { inner }
    }

    pub fn generate_pin(entropy: u32) -> String {
        let mut buf = [0i8; 5];
        unsafe {
            ffi::tvos_airplay_generate_pin(entropy, buf.as_mut_ptr());
            CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned()
        }
    }

    pub fn pin(&self) -> String {
        unsafe { CStr::from_ptr(self.inner.pin.as_ptr()).to_string_lossy().into_owned() }
    }

    pub fn is_pin_required(&self) -> bool {
        self.inner.pin_required != 0
    }

    pub fn is_pin_verified(&self) -> bool {
        self.inner.pin_verified != 0
    }

    pub fn state(&self) -> AirplayState {
        self.inner.state.into()
    }

    pub fn mode(&self) -> AirplayMode {
        self.inner.mode.into()
    }

    pub fn fairplay_stage(&self) -> i32 {
        self.inner.fairplay_stage
    }

    pub fn verify_pin(&mut self, pin: &str) -> Result<(), AirplayError> {
        let c_pin = CString::new(pin).map_err(|_| AirplayError::PinRejected)?;
        let rc = unsafe {
            ffi::tvos_airplay_verify_pin(self.inner.as_mut().get_unchecked_mut(), c_pin.as_ptr())
        };
        if rc != 0 {
            return Err(AirplayError::PinRejected);
        }
        Ok(())
    }

    pub fn playfair_step(&mut self, req_body: &[u8]) -> Result<Vec<u8>, AirplayError> {
        let mut out = vec![0u8; 512];
        let mut out_len = 0usize;
        let rc = unsafe {
            ffi::tvos_airplay_playfair_step(
                self.inner.as_mut().get_unchecked_mut(),
                req_body.as_ptr(),
                req_body.len(),
                out.as_mut_ptr(),
                out.len(),
                &mut out_len,
            )
        };
        if rc != 0 {
            return Err(AirplayError::FairPlayFailed);
        }
        out.truncate(out_len);
        Ok(out)
    }

    pub fn feed_rtsp(&mut self, data: &[u8]) -> Result<Option<AirplayRtspOutcome>, AirplayError> {
        let mut parsed = unsafe { std::mem::zeroed::<ffi::TvosAirplayRtspReq>() };
        let mut resp = vec![0u8; 2048];
        let mut resp_len = 0usize;
        let rc = unsafe {
            ffi::tvos_airplay_feed_rtsp(
                self.inner.as_mut().get_unchecked_mut(),
                data.as_ptr(),
                data.len(),
                &mut parsed,
                resp.as_mut_ptr(),
                resp.len(),
                &mut resp_len,
            )
        };
        if rc < 0 {
            return Err(AirplayError::InvalidRtsp);
        }
        if rc == 0 {
            return Ok(None);
        }
        resp.truncate(resp_len);

        let request = unsafe {
            AirplayRtspRequest {
                method: CStr::from_ptr(parsed.method.as_ptr())
                    .to_string_lossy()
                    .into_owned(),
                uri: CStr::from_ptr(parsed.uri.as_ptr())
                    .to_string_lossy()
                    .into_owned(),
                cseq: CStr::from_ptr(parsed.cseq.as_ptr())
                    .to_string_lossy()
                    .into_owned(),
                content_type: CStr::from_ptr(parsed.content_type.as_ptr())
                    .to_string_lossy()
                    .into_owned(),
                device_id: CStr::from_ptr(parsed.device_id.as_ptr())
                    .to_string_lossy()
                    .into_owned(),
                content_length: parsed.content_length,
            }
        };

        let state = self.state();
        let mode = self.mode();
        let should_pause_playback =
            mode == AirplayMode::AudioOnly && matches!(state, AirplayState::Setup | AirplayState::Recording);
        let should_take_display_handoff =
            mode == AirplayMode::Mirroring && matches!(state, AirplayState::Setup | AirplayState::Recording);

        Ok(Some(AirplayRtspOutcome {
            consumed: rc as usize,
            request,
            response: resp,
            state,
            mode,
            should_pause_playback,
            should_take_display_handoff,
        }))
    }

    pub fn feed_video_h264(&mut self, data: &[u8]) -> Result<(), AirplayError> {
        let rc = unsafe {
            let ptr = &mut self.inner.as_mut().get_unchecked_mut().relay;
            ffi::tvos_airplay_relay_feed(ptr, data.as_ptr(), data.len())
        };
        if rc != 0 {
            return Err(AirplayError::AllocationFailed);
        }
        Ok(())
    }

    pub fn kept_video_h264(&self) -> Option<Vec<u8>> {
        let len = unsafe {
            ffi::tvos_airplay_relay_copy_kept(&self.inner.relay, std::ptr::null_mut(), 0)
        };
        if len == 0 {
            return None;
        }
        let mut buf = vec![0u8; len];
        unsafe {
            ffi::tvos_airplay_relay_copy_kept(&self.inner.relay, buf.as_mut_ptr(), buf.len());
        }
        Some(buf)
    }

    pub fn reset(&mut self, pin_seed: u32, pin_required: bool) {
        unsafe {
            ffi::tvos_airplay_raop_reset(
                self.inner.as_mut().get_unchecked_mut(),
                pin_seed,
                if pin_required { 1 } else { 0 },
            );
        }
    }
}

impl Drop for AirplayReceiver {
    fn drop(&mut self) {
        unsafe {
            ffi::tvos_airplay_raop_destroy(self.inner.as_mut().get_unchecked_mut());
        }
    }
}

unsafe impl Send for AirplayReceiver {}
