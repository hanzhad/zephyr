use std::ffi::{CStr, CString};
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use tvos_protocol::CastReceiverKind;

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
    #[error("airplay transport I/O error: {0}")]
    Io(String),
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
        let mut buf = [0 as std::ffi::c_char; 5];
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

    pub fn video_port(&self) -> u16 {
        self.inner.video_port
    }

    pub fn audio_port(&self) -> u16 {
        self.inner.audio_port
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CastMediaStream {
    AirplayAudio { rtp_port: u16 },
    AirplayMirroring { video_port: u16 },
    MiracastMpegTs { rtp_port: u16 },
}

pub trait CastDecoderSink: Send + Sync {
    fn on_stream_started(&self, stream: CastMediaStream);
    fn on_media_packet(&self, kind: CastReceiverKind, data: &[u8]);
    fn on_stream_stopped(&self, kind: CastReceiverKind);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MdnsServiceRecord {
    pub service_type: String,
    pub instance_name: String,
    pub port: u16,
    pub txt: Vec<(String, String)>,
}

impl MdnsServiceRecord {
    pub fn encode_txt_wire(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for (k, v) in &self.txt {
            let e = format!("{k}={v}");
            let len = e.len().min(u8::MAX as usize);
            out.push(len as u8);
            out.extend_from_slice(&e.as_bytes()[..len]);
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AirplayMdnsConfig {
    pub device_name: String,
    pub device_id: String,
    pub model: String,
    pub airplay_port: u16,
    pub raop_port: u16,
    pub pin_required: bool,
}

pub fn build_airplay_mdns_records(c: &AirplayMdnsConfig) -> (MdnsServiceRecord, MdnsServiceRecord) {
    let (pw, flags) = if c.pin_required { ("true", "0x44") } else { ("false", "0x4") };
    let kv = |p: &[(&str, &str)]| p.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect();
    let ap = MdnsServiceRecord {
        service_type: "_airplay._tcp".into(),
        instance_name: c.device_name.clone(),
        port: c.airplay_port,
        txt: kv(&[
            ("deviceid", &c.device_id), ("features", "0x5A7FFFF7,0x1E"), ("flags", flags),
            ("model", &c.model), ("pw", pw), ("srcvers", "220.68"), ("vv", "2"),
        ]),
    };
    let raop = MdnsServiceRecord {
        service_type: "_raop._tcp".into(),
        instance_name: format!("{}@{}", c.device_id.replace(':', ""), c.device_name),
        port: c.raop_port,
        txt: kv(&[
            ("txtvers", "1"), ("ch", "2"), ("cn", "0,1,2,3"), ("et", "0,3,5"), ("md", "0,1,2"),
            ("pw", pw), ("sr", "44100"), ("ss", "16"), ("tp", "UDP"), ("vs", "220.68"), ("am", &c.model),
        ]),
    };
    (ap, raop)
}

pub struct AirplayTransportHandle {
    pub(crate) addr: SocketAddr,
    pub(crate) tx: Option<oneshot::Sender<()>>,
    pub(crate) task: tokio::task::JoinHandle<()>,
    pub(crate) conns: Arc<Mutex<(bool, Vec<tokio::task::JoinHandle<()>>)>>,
}

impl AirplayTransportHandle {
    pub fn local_addr(&self) -> SocketAddr { self.addr }
    pub async fn stop(mut self) {
        if let Some(tx) = self.tx.take() { let _ = tx.send(()); }
        let _ = (&mut self.task).await;
        let handles = self.conns.lock().map(|mut g| { g.0 = true; std::mem::take(&mut g.1) }).unwrap_or_default();
        for h in handles {
            h.abort();
            let _ = h.await;
        }
    }
}

impl Drop for AirplayTransportHandle {
    fn drop(&mut self) {
        if let Some(tx) = self.tx.take() { let _ = tx.send(()); }
        self.task.abort();
        if let Ok(mut g) = self.conns.lock() {
            g.0 = true;
            for h in g.1.drain(..) { h.abort(); }
        }
    }
}

pub(crate) async fn spawn_accept_loop<F, Fut>(bind: SocketAddr, mut on_conn: F) -> std::io::Result<AirplayTransportHandle>
where
    F: FnMut(TcpStream) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    let l = TcpListener::bind(bind).await?;
    let addr = l.local_addr()?;
    let (tx, mut stop) = oneshot::channel();
    let conns = Arc::new(Mutex::new((false, Vec::<tokio::task::JoinHandle<()>>::new())));
    let conns_bg = Arc::clone(&conns);
    let task = tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut stop => break,
                a = l.accept() => {
                    let Ok((st, _)) = a else { break };
                    if let Ok(mut g) = conns_bg.lock() {
                        if g.0 { break; }
                        g.1.retain(|j| !j.is_finished());
                        g.1.push(tokio::spawn(on_conn(st)));
                    }
                }
            }
        }
    });
    Ok(AirplayTransportHandle { addr, tx: Some(tx), task, conns })
}

fn info_resp(cseq: &str, m: &AirplayMdnsConfig) -> Vec<u8> {
    let body = format!("deviceid={}\r\nmodel={}\r\nname={}\r\nfeatures=0x5A7FFFF7,0x1E\r\nsrcvers=220.68\r\n", m.device_id, m.model, m.device_name);
    let cs = if cseq.is_empty() { String::new() } else { format!("CSeq: {cseq}\r\n") };
    format!("HTTP/1.1 200 OK\r\n{cs}Content-Type: text/plain\r\nContent-Length: {}\r\nServer: AirTunes/220.68\r\n\r\n{body}", body.len()).into_bytes()
}

async fn handle_ap_conn(mut s: TcpStream, rx: Arc<Mutex<AirplayReceiver>>, m: AirplayMdnsConfig, sink: Option<Arc<dyn CastDecoderSink>>) {
    let (mut buf, mut tmp, mut started) = (Vec::with_capacity(4096), [0u8; 2048], false);
    while let Ok(n) = s.read(&mut tmp).await {
        if n == 0 { break; }
        buf.extend_from_slice(&tmp[..n]);
        loop {
            let res = {
                let Ok(mut g) = rx.lock() else { return; };
                g.feed_rtsp(&buf).map(|o| o.map(|out| (out, g.video_port(), g.audio_port())))
            };
            let (out, vp, ap) = match res {
                Ok(Some(v)) => v,
                Ok(None) => break,
                Err(_) => { let _ = s.write_all(b"RTSP/1.0 400 Bad Request\r\nConnection: close\r\n\r\n").await; return; }
            };
            buf.drain(..out.consumed);
            let resp = if out.request.method == "GET" && out.request.uri == "/info" { info_resp(&out.request.cseq, &m) } else { out.response };
            if s.write_all(&resp).await.is_err() || s.flush().await.is_err() { return; }
            if out.state == AirplayState::Recording && !started {
                started = true;
                if let Some(ref sk) = sink {
                    sk.on_stream_started(if out.mode == AirplayMode::Mirroring {
                        CastMediaStream::AirplayMirroring { video_port: vp }
                    } else {
                        CastMediaStream::AirplayAudio { rtp_port: ap }
                    });
                }
            } else if out.state == AirplayState::Teardown {
                started = false;
                if let Some(ref sk) = sink { sk.on_stream_stopped(CastReceiverKind::Airplay); }
                break;
            }
        }
    }
}

pub async fn spawn_airplay_listener(
    bind: SocketAddr,
    rx: Arc<Mutex<AirplayReceiver>>,
    mdns: AirplayMdnsConfig,
    sink: Option<Arc<dyn CastDecoderSink>>,
) -> Result<AirplayTransportHandle, AirplayError> {
    spawn_accept_loop(bind, move |st| handle_ap_conn(st, Arc::clone(&rx), mdns.clone(), sink.clone()))
        .await
        .map_err(|e| AirplayError::Io(e.to_string()))
}
