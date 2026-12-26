//! Runtime `dlopen("libasound.so.2")` PCM and mixer shim.
//! Zero link-time `-lasound` dependency is introduced; hosts without
//! `libasound.so.2` receive [`AudioError::DeviceUnavailable`].

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_long, c_uint, c_ulong, c_void};
use std::ptr;
use std::sync::{Arc, Mutex};

use contracts::common::DeviceId;
use contracts::os::AudioError;

use crate::linux::{AlsaMixerSink, AlsaPcmSink};

const SND_PCM_STREAM_PLAYBACK: c_int = 0;
const SND_PCM_NONBLOCK: c_int = 0x0001;
const SND_PCM_FORMAT_S16_LE: c_int = 2;
const SND_PCM_ACCESS_RW_INTERLEAVED: c_int = 3;
const DEFAULT_LATENCY_US: c_uint = 100_000;

struct LibHandle(*mut c_void);
unsafe impl Send for LibHandle {}
unsafe impl Sync for LibHandle {}
impl Drop for LibHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { libc::dlclose(self.0) };
        }
    }
}

type PcmOpen = unsafe extern "C" fn(*mut *mut c_void, *const c_char, c_int, c_int) -> c_int;
type PcmClose = unsafe extern "C" fn(*mut c_void) -> c_int;
type PcmSetParams = unsafe extern "C" fn(*mut c_void, c_int, c_int, c_uint, c_uint, c_int, c_uint) -> c_int;
type PcmWritei = unsafe extern "C" fn(*mut c_void, *const c_void, c_ulong) -> c_long;
type PcmDrain = unsafe extern "C" fn(*mut c_void) -> c_int;
type PcmRecover = unsafe extern "C" fn(*mut c_void, c_int, c_int) -> c_int;
type Strerror = unsafe extern "C" fn(c_int) -> *const c_char;
type MixOpen = unsafe extern "C" fn(*mut *mut c_void, c_int) -> c_int;
type MixClose = unsafe extern "C" fn(*mut c_void) -> c_int;
type MixAttach = unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int;
type MixRegister = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut *mut c_void) -> c_int;
type MixLoad = unsafe extern "C" fn(*mut c_void) -> c_int;
type MixFirst = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
type MixNext = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
type MixHas = unsafe extern "C" fn(*mut c_void) -> c_int;
type MixRange = unsafe extern "C" fn(*mut c_void, *mut c_long, *mut c_long) -> c_int;
type MixGetVol = unsafe extern "C" fn(*mut c_void, c_int, *mut c_long) -> c_int;
type MixSetVol = unsafe extern "C" fn(*mut c_void, c_long) -> c_int;
type MixSetSw = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;

/// Dynamically loaded `libasound.so.2` function table.
#[derive(Clone)]
pub struct LibAsoundShim {
    _lib: Arc<LibHandle>,
    pcm_open: PcmOpen,
    pcm_close: PcmClose,
    pcm_set_params: PcmSetParams,
    pcm_writei: PcmWritei,
    pcm_drain: PcmDrain,
    pcm_recover: PcmRecover,
    strerror: Strerror,
    mixer_open: MixOpen,
    mixer_close: MixClose,
    mixer_attach: MixAttach,
    mixer_register: MixRegister,
    mixer_load: MixLoad,
    mixer_first: MixFirst,
    mixer_next: MixNext,
    has_vol: MixHas,
    has_sw: MixHas,
    get_range: MixRange,
    get_vol: MixGetVol,
    set_vol: MixSetVol,
    set_sw: MixSetSw,
}

unsafe impl Send for LibAsoundShim {}
unsafe impl Sync for LibAsoundShim {}

impl std::fmt::Debug for LibAsoundShim {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LibAsoundShim").finish_non_exhaustive()
    }
}

impl LibAsoundShim {
    /// Attempts to load `libasound.so.2` via `dlopen`.
    pub fn load() -> Result<Self, AudioError> {
        Self::load_named("libasound.so.2")
    }

    /// Attempts to load the specified ALSA shared library name via `dlopen`.
    pub fn load_named(soname: &str) -> Result<Self, AudioError> {
        let c_name = CString::new(soname).map_err(|_| unavailable(soname, "invalid library name"))?;
        let raw = unsafe { libc::dlopen(c_name.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL) };
        if raw.is_null() {
            let err_ptr = unsafe { libc::dlerror() };
            let detail = if err_ptr.is_null() {
                format!("{soname} unavailable")
            } else {
                format!("{soname} unavailable: {}", unsafe { CStr::from_ptr(err_ptr) }.to_string_lossy())
            };
            return Err(unavailable(soname, detail));
        }
        let lib = Arc::new(LibHandle(raw));
        unsafe {
            Ok(Self {
                pcm_open: sym(&lib, soname, "snd_pcm_open")?,
                pcm_close: sym(&lib, soname, "snd_pcm_close")?,
                pcm_set_params: sym(&lib, soname, "snd_pcm_set_params")?,
                pcm_writei: sym(&lib, soname, "snd_pcm_writei")?,
                pcm_drain: sym(&lib, soname, "snd_pcm_drain")?,
                pcm_recover: sym(&lib, soname, "snd_pcm_recover")?,
                strerror: sym(&lib, soname, "snd_strerror")?,
                mixer_open: sym(&lib, soname, "snd_mixer_open")?,
                mixer_close: sym(&lib, soname, "snd_mixer_close")?,
                mixer_attach: sym(&lib, soname, "snd_mixer_attach")?,
                mixer_register: sym(&lib, soname, "snd_mixer_selem_register")?,
                mixer_load: sym(&lib, soname, "snd_mixer_load")?,
                mixer_first: sym(&lib, soname, "snd_mixer_first_elem")?,
                mixer_next: sym(&lib, soname, "snd_mixer_elem_next")?,
                has_vol: sym(&lib, soname, "snd_mixer_selem_has_playback_volume")?,
                has_sw: sym(&lib, soname, "snd_mixer_selem_has_playback_switch")?,
                get_range: sym(&lib, soname, "snd_mixer_selem_get_playback_volume_range")?,
                get_vol: sym(&lib, soname, "snd_mixer_selem_get_playback_volume")?,
                set_vol: sym(&lib, soname, "snd_mixer_selem_set_playback_volume_all")?,
                set_sw: sym(&lib, soname, "snd_mixer_selem_set_playback_switch_all")?,
                _lib: lib,
            })
        }
    }

    fn err_str(&self, code: c_int) -> String {
        let p = unsafe { (self.strerror)(code) };
        if p.is_null() { format!("ALSA error {code}") } else { unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned() }
    }

    fn probe_pcm(&self, device_name: &str) -> bool {
        let Ok(c_dev) = CString::new(device_name) else { return false };
        let mut handle: *mut c_void = ptr::null_mut();
        if unsafe { (self.pcm_open)(&mut handle, c_dev.as_ptr(), SND_PCM_STREAM_PLAYBACK, SND_PCM_NONBLOCK) } == 0 && !handle.is_null() {
            unsafe { (self.pcm_close)(handle) };
            true
        } else {
            false
        }
    }

    fn with_mixer_elem<T>(&self, dev: &str, want_sw: bool, f: impl FnOnce(*mut c_void) -> Result<T, AudioError>) -> Result<T, AudioError> {
        let card = dev.strip_prefix("plughw:").map_or_else(|| dev.to_owned(), |r| format!("hw:{r}"));
        let c_card = CString::new(card).map_err(|_| AudioError::NoHardwareMixer)?;
        let mut mixer: *mut c_void = ptr::null_mut();
        if unsafe { (self.mixer_open)(&mut mixer, 0) } < 0 || mixer.is_null() {
            return Err(AudioError::NoHardwareMixer);
        }
        let guard = MixerGuard { shim: self, ptr: mixer };
        if unsafe { (self.mixer_attach)(guard.ptr, c_card.as_ptr()) } < 0
            || unsafe { (self.mixer_register)(guard.ptr, ptr::null_mut(), ptr::null_mut()) } < 0
            || unsafe { (self.mixer_load)(guard.ptr) } < 0
        {
            return Err(AudioError::NoHardwareMixer);
        }
        let mut elem = unsafe { (self.mixer_first)(guard.ptr) };
        while !elem.is_null() {
            if (if want_sw { unsafe { (self.has_sw)(elem) } } else { unsafe { (self.has_vol)(elem) } }) != 0 {
                return f(elem);
            }
            elem = unsafe { (self.mixer_next)(elem) };
        }
        Err(AudioError::NoHardwareMixer)
    }
}

struct MixerGuard<'a> { shim: &'a LibAsoundShim, ptr: *mut c_void }
impl Drop for MixerGuard<'_> {
    fn drop(&mut self) {
        if !self.ptr.is_null() { unsafe { (self.shim.mixer_close)(self.ptr) }; }
    }
}

fn unavailable(id: &str, reason: impl Into<String>) -> AudioError {
    AudioError::DeviceUnavailable { device_id: DeviceId(id.to_owned()), reason: reason.into() }
}

unsafe fn sym<T: Copy>(lib: &LibHandle, soname: &str, name: &str) -> Result<T, AudioError> {
    let c_sym = CString::new(name).map_err(|_| unavailable(soname, format!("invalid symbol: {name}")))?;
    let p = libc::dlsym(lib.0, c_sym.as_ptr());
    if p.is_null() { return Err(unavailable(soname, format!("missing symbol {name} in {soname}"))); }
    Ok(std::mem::transmute_copy(&p))
}

struct PcmState { shim: Option<LibAsoundShim>, handle: *mut c_void, channels: u16 }
unsafe impl Send for PcmState {}
impl Default for PcmState {
    fn default() -> Self { Self { shim: None, handle: ptr::null_mut(), channels: 2 } }
}
impl Drop for PcmState {
    fn drop(&mut self) {
        if let Some(shim) = self.shim.take() {
            if !self.handle.is_null() { unsafe { (shim.pcm_close)(self.handle) }; }
        }
    }
}

/// Lazy `libasound.so.2` backend implementing [`AlsaPcmSink`] and [`AlsaMixerSink`].
#[derive(Default)]
pub struct LazyLibAsoundSink { pcm: Mutex<PcmState> }

impl LazyLibAsoundSink {
    fn shim(&self) -> Result<LibAsoundShim, AudioError> {
        let mut st = self.pcm.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(s) = st.shim.clone() { return Ok(s); }
        let s = LibAsoundShim::load()?;
        st.shim = Some(s.clone());
        Ok(s)
    }
}

impl AlsaPcmSink for LazyLibAsoundSink {
    fn open(&self, dev: &str, sample_rate_hz: u32, channels: u16) -> Result<(), AudioError> {
        let shim = self.shim()?;
        let c_dev = CString::new(dev).map_err(|_| unavailable(dev, "invalid ALSA device name"))?;
        let mut st = self.pcm.lock().unwrap_or_else(|p| p.into_inner());
        if !st.handle.is_null() { unsafe { (shim.pcm_close)(st.handle) }; st.handle = ptr::null_mut(); }
        let mut handle: *mut c_void = ptr::null_mut();
        let rc = unsafe { (shim.pcm_open)(&mut handle, c_dev.as_ptr(), SND_PCM_STREAM_PLAYBACK, 0) };
        if rc < 0 || handle.is_null() { return Err(unavailable(dev, shim.err_str(rc))); }
        let prc = unsafe { (shim.pcm_set_params)(handle, SND_PCM_FORMAT_S16_LE, SND_PCM_ACCESS_RW_INTERLEAVED, u32::from(channels), sample_rate_hz, 1, DEFAULT_LATENCY_US) };
        if prc < 0 { unsafe { (shim.pcm_close)(handle) }; return Err(AudioError::StreamFailed { reason: shim.err_str(prc) }); }
        st.handle = handle;
        st.channels = channels;
        Ok(())
    }

    fn write_frames(&self, dev: &str, frames: &[i16]) -> Result<usize, AudioError> {
        let st = self.pcm.lock().unwrap_or_else(|p| p.into_inner());
        let Some(ref shim) = st.shim.as_ref().filter(|_| !st.handle.is_null()) else {
            return Err(AudioError::StreamFailed { reason: format!("PCM device {dev} is not open") });
        };
        let ch = usize::from(st.channels.max(1));
        let written = unsafe { (shim.pcm_writei)(st.handle, frames.as_ptr().cast(), (frames.len() / ch) as c_ulong) };
        if written < 0 {
            let rec = unsafe { (shim.pcm_recover)(st.handle, written as c_int, 1) };
            return if rec < 0 { Err(AudioError::StreamFailed { reason: shim.err_str(rec) }) } else { Ok(0) };
        }
        Ok((written as usize) * ch)
    }

    fn drain(&self, dev: &str) -> Result<(), AudioError> {
        let st = self.pcm.lock().unwrap_or_else(|p| p.into_inner());
        let Some(ref shim) = st.shim.as_ref().filter(|_| !st.handle.is_null()) else {
            return Err(AudioError::StreamFailed { reason: format!("PCM device {dev} is not open") });
        };
        let rc = unsafe { (shim.pcm_drain)(st.handle) };
        if rc < 0 { Err(AudioError::StreamFailed { reason: shim.err_str(rc) }) } else { Ok(()) }
    }

    fn close(&self, _dev: &str) -> Result<(), AudioError> {
        let mut st = self.pcm.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(ref shim) = st.shim {
            if !st.handle.is_null() { unsafe { (shim.pcm_close)(st.handle) }; st.handle = ptr::null_mut(); }
        }
        Ok(())
    }

    fn is_available(&self, dev: &str) -> bool { self.shim().map(|s| s.probe_pcm(dev)).unwrap_or(false) }
}

impl AlsaMixerSink for LazyLibAsoundSink {
    fn get_volume(&self, dev: &str) -> Result<u8, AudioError> {
        let shim = self.shim()?;
        shim.with_mixer_elem(dev, false, |elem| {
            let (mut min, mut max, mut cur): (c_long, c_long, c_long) = (0, 0, 0);
            if unsafe { (shim.get_range)(elem, &mut min, &mut max) } < 0 || max <= min || unsafe { (shim.get_vol)(elem, 0, &mut cur) } < 0 {
                return Err(AudioError::NoHardwareMixer);
            }
            Ok(((cur - min) * 100 / (max - min)).clamp(0, 100) as u8)
        })
    }

    fn set_volume(&self, dev: &str, volume: u8) -> Result<(), AudioError> {
        let shim = self.shim()?;
        let clamped = c_long::from(volume.min(100));
        shim.with_mixer_elem(dev, false, |elem| {
            let (mut min, mut max): (c_long, c_long) = (0, 0);
            if unsafe { (shim.get_range)(elem, &mut min, &mut max) } < 0 || max <= min { return Err(AudioError::NoHardwareMixer); }
            if unsafe { (shim.set_vol)(elem, min + (max - min) * clamped / 100) } < 0 { return Err(AudioError::NoHardwareMixer); }
            Ok(())
        })
    }

    fn set_mute(&self, dev: &str, muted: bool) -> Result<(), AudioError> {
        let shim = self.shim()?;
        shim.with_mixer_elem(dev, true, |elem| {
            if unsafe { (shim.set_sw)(elem, if muted { 0 } else { 1 }) } < 0 { Err(AudioError::NoHardwareMixer) } else { Ok(()) }
        })
    }
}
