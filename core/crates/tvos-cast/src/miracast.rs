use std::ffi::{CStr, CString};
use std::net::SocketAddr;
use std::os::raw::{c_int, c_void};
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tvos_protocol::CastReceiverKind;

use crate::airplay::{AirplayTransportHandle, CastDecoderSink, CastMediaStream, spawn_accept_loop};
use crate::ffi;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MiracastError {
    #[error("invalid MS-MICE message")]
    InvalidMice,
    #[error("invalid WSC vendor extension input")]
    InvalidVendorExtension,
    #[error("invalid EDID input")]
    InvalidEdid,
    #[error("invalid RTSP sink message")]
    InvalidRtsp,
    #[error("invalid RTP packet")]
    InvalidRtp,
    #[error("miracast transport I/O error: {0}")]
    Io(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MiceSourceReady {
    pub friendly_name: String,
    pub rtsp_port: u16,
    pub source_id: Option<[u8; 16]>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MiceCommand {
    SourceReady(MiceSourceReady),
    StopProjection,
    Unknown { command: u8, payload: Vec<u8> },
}

unsafe extern "C" fn mice_trampoline(
    command: u8,
    tlv_bytes: *const u8,
    tlv_len: usize,
    user_data: *mut c_void,
) {
    let out = unsafe { &mut *(user_data as *mut Vec<MiceCommand>) };
    let slice = if tlv_bytes.is_null() || tlv_len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(tlv_bytes, tlv_len) }
    };
    match command {
        ffi::TVOS_MICE_SOURCE_READY => {
            let mut info = unsafe { std::mem::zeroed::<ffi::TvosMiceSourceReady>() };
            unsafe {
                ffi::tvos_mice_parse_source_ready(slice.as_ptr(), slice.len(), &mut info);
            }
            let friendly_name = unsafe {
                CStr::from_ptr(info.friendly_name.as_ptr())
                    .to_string_lossy()
                    .into_owned()
            };
            let source_id = if info.has_source_id != 0 {
                Some(info.source_id)
            } else {
                None
            };
            out.push(MiceCommand::SourceReady(MiceSourceReady {
                friendly_name,
                rtsp_port: info.rtsp_port,
                source_id,
            }));
        }
        ffi::TVOS_MICE_STOP_PROJECTION => {
            out.push(MiceCommand::StopProjection);
        }
        other => {
            out.push(MiceCommand::Unknown {
                command: other,
                payload: slice.to_vec(),
            });
        }
    }
}

/// MS-MICE TCP 7250 TLV framer backed by `csrc/miracast_mice.c`.
pub struct MiceFramer {
    inner: Pin<Box<ffi::TvosMiceStream>>,
}

impl MiceFramer {
    pub fn new() -> Self {
        let mut inner = Box::pin(unsafe { std::mem::zeroed::<ffi::TvosMiceStream>() });
        unsafe {
            ffi::tvos_mice_stream_init(inner.as_mut().get_unchecked_mut());
        }
        Self { inner }
    }

    pub fn feed(&mut self, data: &[u8]) -> Result<Vec<MiceCommand>, MiracastError> {
        let mut cmds: Vec<MiceCommand> = Vec::new();
        let rc = unsafe {
            ffi::tvos_mice_stream_feed(
                self.inner.as_mut().get_unchecked_mut(),
                data.as_ptr(),
                data.len(),
                Some(mice_trampoline),
                (&mut cmds as *mut Vec<MiceCommand>) as *mut c_void,
            )
        };
        if rc < 0 {
            return Err(MiracastError::InvalidMice);
        }
        Ok(cmds)
    }

    pub fn reset(&mut self) {
        unsafe {
            ffi::tvos_mice_stream_reset(self.inner.as_mut().get_unchecked_mut());
        }
    }
}

impl Default for MiceFramer {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for MiceFramer {
    fn drop(&mut self) {
        unsafe {
            ffi::tvos_mice_stream_destroy(self.inner.as_mut().get_unchecked_mut());
        }
    }
}

unsafe impl Send for MiceFramer {}

/// Builds the Microsoft `00 01 37` WSC vendor extension (`0x2001`, `0x2002`, `0x2005`).
pub fn build_wsc_vendor_extension(hostname: &str, ipv4: &str) -> Result<Vec<u8>, MiracastError> {
    let c_host = CString::new(hostname).map_err(|_| MiracastError::InvalidVendorExtension)?;
    let c_ip = CString::new(ipv4).map_err(|_| MiracastError::InvalidVendorExtension)?;
    let mut buf = vec![0u8; 512];
    let mut out_len = 0usize;
    let rc = unsafe {
        ffi::tvos_miracast_build_wsc_extension(
            c_host.as_ptr(),
            c_ip.as_ptr(),
            buf.as_mut_ptr(),
            buf.len(),
            &mut out_len,
        )
    };
    if rc != 0 {
        return Err(MiracastError::InvalidVendorExtension);
    }
    buf.truncate(out_len);
    Ok(buf)
}

/// Builds the 128-byte EDID 1.3 `1920x1080p60` block with valid checksum.
pub fn build_edid_1080p60() -> [u8; 128] {
    let mut edid = [0u8; 128];
    unsafe {
        ffi::tvos_miracast_build_edid_1080p60(edid.as_mut_ptr());
    }
    edid
}

/// Formats an EDID block as `"<4-hex block count> <hex>"` for `wfd_display_edid`.
pub fn format_edid_wfd(edid: &[u8]) -> Result<String, MiracastError> {
    let mut out = vec![0 as std::ffi::c_char; edid.len() * 2 + 16];
    let rc = unsafe {
        ffi::tvos_miracast_format_edid_wfd(
            edid.as_ptr(),
            edid.len(),
            out.as_mut_ptr(),
            out.len(),
        )
    };
    if rc < 0 {
        return Err(MiracastError::InvalidEdid);
    }
    Ok(unsafe { CStr::from_ptr(out.as_ptr()).to_string_lossy().into_owned() })
}

struct RtspSinkCallbacks {
    tx: Vec<Vec<u8>>,
    before_play_count: u32,
    playing_count: u32,
    fail_before_play: bool,
}

unsafe extern "C" fn wfd_send_cb(data: *const u8, len: usize, user_data: *mut c_void) {
    let state = unsafe { &mut *(user_data as *mut RtspSinkCallbacks) };
    if !data.is_null() && len > 0 {
        let slice = unsafe { std::slice::from_raw_parts(data, len) };
        state.tx.push(slice.to_vec());
    }
}

unsafe extern "C" fn wfd_before_play_cb(user_data: *mut c_void) -> c_int {
    let state = unsafe { &mut *(user_data as *mut RtspSinkCallbacks) };
    state.before_play_count += 1;
    if state.fail_before_play { -1 } else { 0 }
}

unsafe extern "C" fn wfd_on_playing_cb(user_data: *mut c_void) -> c_int {
    let state = unsafe { &mut *(user_data as *mut RtspSinkCallbacks) };
    state.playing_count += 1;
    0
}

/// Wi-Fi Display (MS-WFDPE) `RtspSink` M1–M7 state machine backed by `csrc/miracast_mice.c`.
pub struct RtspSink {
    inner: Pin<Box<ffi::TvosWfdRtspSink>>,
    callbacks: Pin<Box<RtspSinkCallbacks>>,
}

impl RtspSink {
    pub fn new(rtp_port: u16) -> Self {
        let mut callbacks = Box::pin(RtspSinkCallbacks {
            tx: Vec::new(),
            before_play_count: 0,
            playing_count: 0,
            fail_before_play: false,
        });
        let mut inner = Box::pin(unsafe { std::mem::zeroed::<ffi::TvosWfdRtspSink>() });
        unsafe {
            let cb_ptr = callbacks.as_mut().get_unchecked_mut() as *mut RtspSinkCallbacks as *mut c_void;
            ffi::tvos_wfd_rtsp_sink_init(
                inner.as_mut().get_unchecked_mut(),
                rtp_port,
                Some(wfd_send_cb),
                Some(wfd_before_play_cb),
                Some(wfd_on_playing_cb),
                cb_ptr,
            );
        }
        Self { inner, callbacks }
    }

    pub fn set_fps30(&mut self, fps30: bool) {
        unsafe {
            self.inner.as_mut().get_unchecked_mut().fps30 = if fps30 { 1 } else { 0 };
        }
    }

    pub fn set_fail_before_play(&mut self, fail: bool) {
        unsafe {
            self.callbacks.as_mut().get_unchecked_mut().fail_before_play = fail;
        }
    }

    pub fn feed(&mut self, data: &[u8]) -> Result<usize, MiracastError> {
        let rc = unsafe {
            ffi::tvos_wfd_rtsp_sink_feed(
                self.inner.as_mut().get_unchecked_mut(),
                data.as_ptr(),
                data.len(),
            )
        };
        if rc < 0 {
            return Err(MiracastError::InvalidRtsp);
        }
        Ok(rc as usize)
    }

    pub fn drain_outgoing(&mut self) -> Vec<Vec<u8>> {
        unsafe { std::mem::take(&mut self.callbacks.as_mut().get_unchecked_mut().tx) }
    }

    pub fn request_idr(&mut self) {
        unsafe {
            ffi::tvos_wfd_rtsp_sink_request_idr(self.inner.as_mut().get_unchecked_mut());
        }
    }

    pub fn teardown(&mut self) {
        unsafe {
            ffi::tvos_wfd_rtsp_sink_teardown(self.inner.as_mut().get_unchecked_mut());
        }
    }

    pub fn reset(&mut self) {
        unsafe {
            ffi::tvos_wfd_rtsp_sink_reset(self.inner.as_mut().get_unchecked_mut());
            let cb = self.callbacks.as_mut().get_unchecked_mut();
            cb.tx.clear();
            cb.before_play_count = 0;
            cb.playing_count = 0;
        }
    }

    pub fn is_playing(&self) -> bool {
        self.inner.playing != 0
    }

    pub fn is_ended(&self) -> bool {
        self.inner.ended != 0
    }

    pub fn end_reason(&self) -> Option<String> {
        if self.inner.ended == 0 {
            return None;
        }
        Some(unsafe {
            CStr::from_ptr(self.inner.end_reason.as_ptr())
                .to_string_lossy()
                .into_owned()
        })
    }

    pub fn presentation_url(&self) -> String {
        unsafe {
            CStr::from_ptr(self.inner.url.as_ptr())
                .to_string_lossy()
                .into_owned()
        }
    }

    pub fn video_format(&self) -> String {
        unsafe {
            CStr::from_ptr(self.inner.video_format.as_ptr())
                .to_string_lossy()
                .into_owned()
        }
    }

    pub fn session_id(&self) -> String {
        unsafe {
            CStr::from_ptr(self.inner.session.as_ptr())
                .to_string_lossy()
                .into_owned()
        }
    }

    pub fn timeout_secs(&self) -> u32 {
        self.inner.timeout_secs
    }

    pub fn idr_count(&self) -> u32 {
        self.inner.idr_count
    }

    pub fn before_play_count(&self) -> u32 {
        self.callbacks.before_play_count
    }

    pub fn playing_count(&self) -> u32 {
        self.callbacks.playing_count
    }

    pub fn rtp_port(&self) -> u16 {
        self.inner.rtp_port
    }
}

impl Drop for RtspSink {
    fn drop(&mut self) {
        unsafe {
            ffi::tvos_wfd_rtsp_sink_destroy(self.inner.as_mut().get_unchecked_mut());
        }
    }
}

unsafe impl Send for RtspSink {}

unsafe extern "C" fn rtp_emit_trampoline(payload: *const u8, len: usize, user_data: *mut c_void) {
    let out = unsafe { &mut *(user_data as *mut Vec<Vec<u8>>) };
    if !payload.is_null() && len > 0 {
        out.push(unsafe { std::slice::from_raw_parts(payload, len) }.to_vec());
    } else if len == 0 {
        out.push(Vec::new());
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RtpPushResult {
    pub payloads: Vec<Vec<u8>>,
    pub lost: u32,
    pub idr_needed: bool,
}

/// 16-bit sequence `RtpOrder` reorder buffer (`REORDER = 3`) + RTP parser backed by C.
pub struct RtpReorderBuffer {
    inner: Pin<Box<ffi::TvosRtpOrder>>,
}

impl RtpReorderBuffer {
    pub const REORDER_WINDOW: usize = ffi::TVOS_MIRACAST_RTP_REORDER;

    pub fn new() -> Self {
        let mut inner = Box::pin(unsafe { std::mem::zeroed::<ffi::TvosRtpOrder>() });
        unsafe {
            ffi::tvos_miracast_rtp_order_init(inner.as_mut().get_unchecked_mut());
        }
        Self { inner }
    }

    pub fn parse_rtp(pkt: &[u8]) -> Result<(u16, &[u8]), MiracastError> {
        let mut seq = 0u16;
        let mut off = 0usize;
        let mut len = 0usize;
        let rc = unsafe {
            ffi::tvos_miracast_parse_rtp(
                pkt.as_ptr(),
                pkt.len(),
                &mut seq,
                &mut off,
                &mut len,
            )
        };
        if rc != 0 || off + len > pkt.len() {
            return Err(MiracastError::InvalidRtp);
        }
        Ok((seq, &pkt[off..off + len]))
    }

    pub fn push(&mut self, seq: u16, payload: &[u8]) -> RtpPushResult {
        let mut payloads: Vec<Vec<u8>> = Vec::new();
        let lost = unsafe {
            ffi::tvos_miracast_rtp_order_push(
                self.inner.as_mut().get_unchecked_mut(),
                seq,
                payload.as_ptr(),
                payload.len(),
                Some(rtp_emit_trampoline),
                (&mut payloads as *mut Vec<Vec<u8>>) as *mut c_void,
            )
        };
        RtpPushResult {
            payloads,
            lost,
            idr_needed: self.inner.idr_needed != 0,
        }
    }

    pub fn push_rtp_packet(&mut self, pkt: &[u8]) -> Result<RtpPushResult, MiracastError> {
        let (seq, payload) = Self::parse_rtp(pkt)?;
        Ok(self.push(seq, payload))
    }

    pub fn clear_idr_needed(&mut self) {
        unsafe {
            self.inner.as_mut().get_unchecked_mut().idr_needed = 0;
        }
    }

    pub fn lost_total(&self) -> u64 {
        self.inner.lost_total
    }

    pub fn packets_in(&self) -> u64 {
        self.inner.packets_in
    }

    pub fn packets_out(&self) -> u64 {
        self.inner.packets_out
    }

    pub fn reset(&mut self) {
        unsafe {
            ffi::tvos_miracast_rtp_order_reset(self.inner.as_mut().get_unchecked_mut());
        }
    }
}

impl Default for RtpReorderBuffer {
    fn default() -> Self {
        Self::new()
    }
}

unsafe impl Send for RtpReorderBuffer {}

/// Convenience Miracast receiver pairing `MiceFramer`, `RtspSink`, and `RtpReorderBuffer`.
pub struct MiracastReceiver {
    pub mice: MiceFramer,
    pub rtsp: RtspSink,
    pub rtp: RtpReorderBuffer,
    pub peer_name: Option<String>,
    pub peer_rtsp_port: Option<u16>,
}

impl MiracastReceiver {
    pub fn new(rtp_port: u16) -> Self {
        Self {
            mice: MiceFramer::new(),
            rtsp: RtspSink::new(rtp_port),
            rtp: RtpReorderBuffer::new(),
            peer_name: None,
            peer_rtsp_port: None,
        }
    }

    pub fn feed_mice(&mut self, bytes: &[u8]) -> Result<Vec<MiceCommand>, MiracastError> {
        let cmds = self.mice.feed(bytes)?;
        for cmd in &cmds {
            match cmd {
                MiceCommand::SourceReady(sr) => {
                    self.peer_name = Some(sr.friendly_name.clone());
                    self.peer_rtsp_port = Some(sr.rtsp_port);
                }
                MiceCommand::StopProjection => {
                    self.rtsp.teardown();
                }
                MiceCommand::Unknown { .. } => {}
            }
        }
        Ok(cmds)
    }

    pub fn feed_rtp_and_check_idr(&mut self, pkt: &[u8]) -> Result<RtpPushResult, MiracastError> {
        let res = self.rtp.push_rtp_packet(pkt)?;
        if res.idr_needed {
            self.rtsp.request_idr();
            self.rtp.clear_idr_needed();
        }
        Ok(res)
    }

    pub fn reset(&mut self) {
        self.mice.reset();
        self.rtsp.reset();
        self.rtp.reset();
        self.peer_name = None;
        self.peer_rtsp_port = None;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WpaP2pGoConfig {
    pub interface: String,
    pub device_name: String,
    pub go_intent: u8,
    pub rtsp_port: u16,
    pub wfd_subelems_hex: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WpaP2pEvent {
    GroupStarted { interface: String, role: String, ssid: String, go_dev_addr: String },
    GroupRemoved { interface: String, reason: String },
    PeerConnected { peer_mac: String },
    PeerDisconnected { peer_mac: String },
}

pub fn build_wpa_cli_p2p_go_commands(c: &WpaP2pGoConfig) -> Vec<Vec<String>> {
    let sub = if c.wfd_subelems_hex.is_empty() { format!("00060011{:04x}0032", c.rtsp_port) } else { c.wfd_subelems_hex.clone() };
    let intent = c.go_intent.min(15).to_string();
    let cmd = |a: &[&str]| {
        let mut v = vec!["wpa_cli".into(), "-i".into(), c.interface.clone()];
        v.extend(a.iter().map(|s| (*s).into()));
        v
    };
    vec![
        cmd(&["SET", "device_name", &c.device_name]), cmd(&["SET", "p2p_go_intent", &intent]),
        cmd(&["SET", "wifi_display", "1"]), cmd(&["WFD_SUBELEM_SET", "0", &sub]),
        cmd(&["P2P_GROUP_ADD", "persistent=0"]), cmd(&["WPS_PBC"]),
    ]
}

fn kv(line: &str, key: &str) -> String {
    let p = format!("{key}=");
    line.split_whitespace().find_map(|t| t.strip_prefix(&p)).map(|v| v.trim_matches('"').into()).unwrap_or_default()
}

pub fn parse_wpa_p2p_event(line: &str) -> Option<WpaP2pEvent> {
    let t = line.trim();
    let mut it = t.split_whitespace();
    match it.next()? {
        "P2P-GROUP-STARTED" => Some(WpaP2pEvent::GroupStarted {
            interface: it.next()?.into(), role: it.next()?.into(),
            ssid: kv(t, "ssid"), go_dev_addr: kv(t, "go_dev_addr"),
        }),
        "P2P-GROUP-REMOVED" => Some(WpaP2pEvent::GroupRemoved { interface: it.next()?.into(), reason: kv(t, "reason") }),
        "AP-STA-CONNECTED" => Some(WpaP2pEvent::PeerConnected { peer_mac: it.next()?.into() }),
        "AP-STA-DISCONNECTED" => Some(WpaP2pEvent::PeerDisconnected { peer_mac: it.next()?.into() }),
        _ => None,
    }
}

pub struct MiracastTransportHandle {
    inner: AirplayTransportHandle,
    rtp_port: u16,
}

impl MiracastTransportHandle {
    pub fn local_addr(&self) -> SocketAddr { self.inner.local_addr() }
    pub fn rtp_port(&self) -> u16 { self.rtp_port }
    pub async fn stop(self) { self.inner.stop().await; }
}

async fn handle_wfd_conn(mut s: TcpStream, rx: Arc<Mutex<MiracastReceiver>>, sink: Option<Arc<dyn CastDecoderSink>>) {
    let (mut tmp, mut started) = ([0u8; 4096], false);
    while let Ok(n) = s.read(&mut tmp).await {
        if n == 0 { break; }
        let step = {
            let Ok(mut g) = rx.lock() else { return; };
            g.rtsp.feed(&tmp[..n]).ok().map(|_| (g.rtsp.drain_outgoing(), g.rtsp.is_playing(), g.rtsp.is_ended(), g.rtsp.rtp_port()))
        };
        let Some((out, playing, ended, rtp_port)) = step else {
            let _ = s.write_all(b"RTSP/1.0 400 Bad Request\r\nConnection: close\r\n\r\n").await;
            break;
        };
        if !out.is_empty() {
            let buf: Vec<u8> = out.into_iter().flatten().collect();
            if s.write_all(&buf).await.is_err() || s.flush().await.is_err() { break; }
        }
        if playing && !started {
            started = true;
            if let Some(ref sk) = sink { sk.on_stream_started(CastMediaStream::MiracastMpegTs { rtp_port }); }
        }
        if ended {
            if let Some(ref sk) = sink { sk.on_stream_stopped(CastReceiverKind::Miracast); }
            break;
        }
    }
}

pub async fn spawn_miracast_rtsp_listener(
    bind: SocketAddr,
    rx: Arc<Mutex<MiracastReceiver>>,
    sink: Option<Arc<dyn CastDecoderSink>>,
) -> Result<MiracastTransportHandle, MiracastError> {
    let rtp_port = rx.lock().map(|r| r.rtsp.rtp_port()).map_err(|_| MiracastError::Io("miracast lock poisoned".into()))?;
    let inner = spawn_accept_loop(bind, move |st| handle_wfd_conn(st, Arc::clone(&rx), sink.clone()))
        .await
        .map_err(|e| MiracastError::Io(e.to_string()))?;
    Ok(MiracastTransportHandle { inner, rtp_port })
}
