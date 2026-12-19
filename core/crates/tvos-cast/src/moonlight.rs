use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};
use std::pin::Pin;

use crate::ffi;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MoonlightError {
    #[error("invalid moonlight RTP/FEC packet")]
    InvalidPacket,
    #[error("unrecoverable FEC loss")]
    UnrecoverableLoss,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoonlightFrame {
    pub frame_index: u32,
    pub annexb_data: Vec<u8>,
    pub is_idr: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoonlightIdrRequest {
    pub frame_index: u32,
    pub reason: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MoonlightStats {
    pub zero_reorder: bool,
    pub packets_received: u64,
    pub frames_assembled: u64,
    pub fec_recovered_shards: u64,
    pub unrecoverable_frames: u64,
    pub idr_requests: u64,
}

struct MoonlightCallbacks {
    frames: Vec<MoonlightFrame>,
    idr_requests: Vec<MoonlightIdrRequest>,
}

unsafe extern "C" fn ml_frame_trampoline(
    frame_index: u32,
    annexb_data: *const u8,
    len: usize,
    is_idr: c_int,
    user_data: *mut c_void,
) {
    let cb = unsafe { &mut *(user_data as *mut MoonlightCallbacks) };
    let data = if annexb_data.is_null() || len == 0 {
        Vec::new()
    } else {
        unsafe { std::slice::from_raw_parts(annexb_data, len) }.to_vec()
    };
    cb.frames.push(MoonlightFrame {
        frame_index,
        annexb_data: data,
        is_idr: is_idr != 0,
    });
}

unsafe extern "C" fn ml_idr_trampoline(
    frame_index: u32,
    reason: *const c_char,
    user_data: *mut c_void,
) {
    let cb = unsafe { &mut *(user_data as *mut MoonlightCallbacks) };
    let reason_str = if reason.is_null() {
        "idr_requested".to_owned()
    } else {
        unsafe { CStr::from_ptr(reason).to_string_lossy().into_owned() }
    };
    cb.idr_requests.push(MoonlightIdrRequest {
        frame_index,
        reason: reason_str,
    });
}

/// Moonlight/Sunshine zero-reorder H.264 RTP depacketizer + FEC parity tracker backed by C.
pub struct MoonlightReceiver {
    inner: Pin<Box<ffi::TvosMoonlightCtx>>,
    callbacks: Pin<Box<MoonlightCallbacks>>,
}

impl MoonlightReceiver {
    pub fn new() -> Self {
        let mut callbacks = Box::pin(MoonlightCallbacks {
            frames: Vec::new(),
            idr_requests: Vec::new(),
        });
        let mut inner = Box::pin(unsafe { std::mem::zeroed::<ffi::TvosMoonlightCtx>() });
        unsafe {
            let ptr = callbacks.as_mut().get_unchecked_mut() as *mut MoonlightCallbacks as *mut c_void;
            ffi::tvos_moonlight_init(
                inner.as_mut().get_unchecked_mut(),
                Some(ml_frame_trampoline),
                Some(ml_idr_trampoline),
                ptr,
            );
        }
        Self { inner, callbacks }
    }

    pub fn is_zero_reorder(&self) -> bool {
        self.inner.zero_reorder != 0
    }

    pub fn feed_rtp(&mut self, pkt: &[u8]) -> Result<(), MoonlightError> {
        let rc = unsafe {
            ffi::tvos_moonlight_feed_rtp(
                self.inner.as_mut().get_unchecked_mut(),
                pkt.as_ptr(),
                pkt.len(),
            )
        };
        if rc != 0 {
            return Err(MoonlightError::InvalidPacket);
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn feed_fec_shard(
        &mut self,
        frame_index: u32,
        block_index: u8,
        shard_index: u16,
        nr_data_shards: u16,
        nr_fec_shards: u16,
        shard_data: &[u8],
        is_eof: bool,
    ) -> Result<bool, MoonlightError> {
        let rc = unsafe {
            ffi::tvos_moonlight_feed_fec_shard(
                self.inner.as_mut().get_unchecked_mut(),
                frame_index,
                block_index,
                shard_index,
                nr_data_shards,
                nr_fec_shards,
                shard_data.as_ptr(),
                shard_data.len(),
                if is_eof { 1 } else { 0 },
            )
        };
        if rc < 0 {
            return Err(MoonlightError::UnrecoverableLoss);
        }
        Ok(rc == 1)
    }

    pub fn request_idr(&mut self, frame_index: u32, reason: &str) {
        let c_reason = CString::new(reason).unwrap_or_else(|_| CString::new("idr").unwrap());
        unsafe {
            ffi::tvos_moonlight_request_idr(
                self.inner.as_mut().get_unchecked_mut(),
                frame_index,
                c_reason.as_ptr(),
            );
        }
    }

    pub fn drain_frames(&mut self) -> Vec<MoonlightFrame> {
        unsafe { std::mem::take(&mut self.callbacks.as_mut().get_unchecked_mut().frames) }
    }

    pub fn drain_idr_requests(&mut self) -> Vec<MoonlightIdrRequest> {
        unsafe { std::mem::take(&mut self.callbacks.as_mut().get_unchecked_mut().idr_requests) }
    }

    pub fn stats(&self) -> MoonlightStats {
        MoonlightStats {
            zero_reorder: self.inner.zero_reorder != 0,
            packets_received: self.inner.packets_received,
            frames_assembled: self.inner.frames_assembled,
            fec_recovered_shards: self.inner.fec_recovered_shards,
            unrecoverable_frames: self.inner.unrecoverable_frames,
            idr_requests: self.inner.idr_requests,
        }
    }

    pub fn reset(&mut self) {
        unsafe {
            ffi::tvos_moonlight_reset(self.inner.as_mut().get_unchecked_mut());
            let cb = self.callbacks.as_mut().get_unchecked_mut();
            cb.frames.clear();
            cb.idr_requests.clear();
        }
    }
}

impl Default for MoonlightReceiver {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for MoonlightReceiver {
    fn drop(&mut self) {
        unsafe {
            ffi::tvos_moonlight_destroy(self.inner.as_mut().get_unchecked_mut());
        }
    }
}

unsafe impl Send for MoonlightReceiver {}
