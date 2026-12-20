use std::ffi::{CStr, CString, c_char, c_double, c_int, c_void};
use std::ptr;

use thiserror::Error;
use tvos_protocol::AbrCap;

pub const P720_HLS_BITRATE_CAP: &str = "4000000";
pub const P1080_HLS_BITRATE_CAP: &str = "8000000";
pub const DEFAULT_DEMUXER_MAX_BYTES: usize = 32 * 1024 * 1024;
pub const DEFAULT_CACHE_SECS: u32 = 15;
pub const HIGH_SPEED_THRESHOLD: f64 = 1.25;

#[repr(C)]
struct MpvHandle {
    _private: [u8; 0],
}

#[repr(C)]
struct MpvRenderContext {
    _private: [u8; 0],
}

pub type MpvGetProcAddressFn =
    unsafe extern "C" fn(ctx: *mut c_void, name: *const c_char) -> *mut c_void;

unsafe extern "C" {
    fn tvos_mpv_create() -> *mut MpvHandle;
    fn tvos_mpv_init(ctx: *mut MpvHandle) -> c_int;
    fn tvos_mpv_command(ctx: *mut MpvHandle, args: *const *const c_char) -> c_int;
    fn tvos_mpv_set_option_string(
        ctx: *mut MpvHandle,
        name: *const c_char,
        value: *const c_char,
    ) -> c_int;
    fn tvos_mpv_set_property_string(
        ctx: *mut MpvHandle,
        name: *const c_char,
        value: *const c_char,
    ) -> c_int;
    fn tvos_mpv_get_property_string(ctx: *mut MpvHandle, name: *const c_char) -> *mut c_char;
    fn tvos_mpv_free_string(str_ptr: *mut c_char);
    fn tvos_mpv_get_double(
        ctx: *mut MpvHandle,
        name: *const c_char,
        out_value: *mut c_double,
    ) -> c_int;
    fn tvos_mpv_set_double(ctx: *mut MpvHandle, name: *const c_char, value: c_double) -> c_int;
    fn tvos_mpv_get_flag(ctx: *mut MpvHandle, name: *const c_char, out_flag: *mut c_int) -> c_int;
    fn tvos_mpv_set_flag(ctx: *mut MpvHandle, name: *const c_char, flag: c_int) -> c_int;
    fn tvos_mpv_poll_event(
        ctx: *mut MpvHandle,
        out_end_reason: *mut c_int,
        out_end_error: *mut c_int,
    ) -> c_int;
    fn tvos_mpv_error_string(error: c_int) -> *const c_char;
    fn tvos_mpv_destroy(ctx: *mut MpvHandle);
    fn tvos_mpv_render_context_create(
        ctx: *mut MpvHandle,
        get_proc_address: MpvGetProcAddressFn,
        get_proc_address_ctx: *mut c_void,
        out_render_ctx: *mut *mut MpvRenderContext,
    ) -> c_int;
    fn tvos_mpv_render_context_render(
        render_ctx: *mut MpvRenderContext,
        fbo: c_int,
        width: c_int,
        height: c_int,
        flip_y: c_int,
    ) -> c_int;
    fn tvos_mpv_render_context_update(render_ctx: *mut MpvRenderContext) -> u64;
    fn tvos_mpv_render_context_report_swap(render_ctx: *mut MpvRenderContext);
    fn tvos_mpv_render_context_free(render_ctx: *mut MpvRenderContext);
}

#[derive(Debug, Error)]
pub enum MpvError {
    #[error("failed to create libmpv handle")]
    CreateFailed,
    #[error("libmpv error ({code}): {message}")]
    MpvCode { code: i32, message: String },
    #[error("invalid string argument containing NUL byte")]
    InvalidString,
    #[error("libmpv OpenGL render context is not initialized")]
    RenderContextNotInitialized,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MpvEventKind {
    None,
    StartFile,
    EndFile { reason: i32, error: i32 },
    FileLoaded,
    PlaybackRestart,
    Seek,
    Shutdown,
    Other(i32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MpvConfig {
    pub headless: bool,
    pub hwdec: String,
    pub cache_secs: u32,
    pub demuxer_max_bytes: usize,
    pub base_quality_cap: AbrCap,
}

impl Default for MpvConfig {
    fn default() -> Self {
        Self::headless()
    }
}

impl MpvConfig {
    pub fn headless() -> Self {
        Self {
            headless: true,
            hwdec: "auto-safe".to_owned(),
            cache_secs: DEFAULT_CACHE_SECS,
            demuxer_max_bytes: DEFAULT_DEMUXER_MAX_BYTES,
            base_quality_cap: AbrCap::P1080,
        }
    }

    pub fn drm() -> Self {
        Self {
            headless: false,
            hwdec: "auto-safe".to_owned(),
            cache_secs: DEFAULT_CACHE_SECS,
            demuxer_max_bytes: DEFAULT_DEMUXER_MAX_BYTES,
            base_quality_cap: AbrCap::P1080,
        }
    }
}

fn mpv_err(code: c_int) -> MpvError {
    let msg = unsafe {
        let ptr = tvos_mpv_error_string(code);
        if ptr.is_null() {
            "unknown mpv error".to_owned()
        } else {
            CStr::from_ptr(ptr).to_string_lossy().into_owned()
        }
    };
    MpvError::MpvCode {
        code,
        message: msg,
    }
}

fn check_rc(rc: c_int) -> Result<(), MpvError> {
    if rc < 0 {
        Err(mpv_err(rc))
    } else {
        Ok(())
    }
}

fn cstr(s: &str) -> Result<CString, MpvError> {
    CString::new(s).map_err(|_| MpvError::InvalidString)
}

fn hls_bitrate_for_cap(cap: AbrCap) -> &'static str {
    match cap {
        AbrCap::P720 => P720_HLS_BITRATE_CAP,
        AbrCap::P1080 => P1080_HLS_BITRATE_CAP,
        AbrCap::Unlimited => "max",
    }
}

pub struct MpvEngine {
    handle: *mut MpvHandle,
    render_ctx: *mut MpvRenderContext,
    config: MpvConfig,
    active_audio_filter: String,
    speed: f64,
    abr_cap: AbrCap,
    high_speed_offload: bool,
    media_loaded: bool,
    last_seek_ms: Option<i64>,
    paused: bool,
    volume: u8,
    muted: bool,
}

// `libmpv` documents `mpv_handle` client API calls as thread-safe; we still
// guard mutable wrapper state under Rust ownership / Mutex.
unsafe impl Send for MpvEngine {}

impl MpvEngine {
    pub fn new(config: MpvConfig) -> Result<Self, MpvError> {
        let handle = unsafe { tvos_mpv_create() };
        if handle.is_null() {
            return Err(MpvError::CreateFailed);
        }

        let mut engine = Self {
            handle,
            render_ctx: ptr::null_mut(),
            config: config.clone(),
            active_audio_filter: "scaletempo2".to_owned(),
            speed: 1.0,
            abr_cap: config.base_quality_cap,
            high_speed_offload: false,
            media_loaded: false,
            last_seek_ms: None,
            paused: false,
            volume: 100,
            muted: false,
        };

        engine.configure_pre_init()?;

        let rc = unsafe { tvos_mpv_init(engine.handle) };
        if rc < 0 {
            // If scaletempo2 caused initialization failure on a constrained ffmpeg build,
            // recreate and retry with scaletempo fallback.
            if engine.active_audio_filter == "scaletempo2" {
                engine.active_audio_filter = "scaletempo".to_owned();
                let retry_handle = unsafe { tvos_mpv_create() };
                if retry_handle.is_null() {
                    return Err(mpv_err(rc));
                }
                unsafe { tvos_mpv_destroy(engine.handle) };
                engine.handle = retry_handle;
                engine.configure_pre_init()?;
                check_rc(unsafe { tvos_mpv_init(engine.handle) })?;
            } else {
                return Err(mpv_err(rc));
            }
        }

        Ok(engine)
    }

    fn configure_pre_init(&mut self) -> Result<(), MpvError> {
        self.set_option_string("terminal", "no")?;
        self.set_option_string("msg-level", "all=no")?;
        self.set_option_string("ytdl", "no")?;

        if self.config.headless {
            self.set_option_string("vo", "null")?;
            self.set_option_string("ao", "null")?;
        } else {
            self.set_option_string("vo", "libmpv")?;
        }

        self.set_option_string("hwdec", &self.config.hwdec.clone())?;
        self.set_option_string("cache", "yes")?;
        let cache_secs = self.config.cache_secs.to_string();
        self.set_option_string("cache-secs", &cache_secs)?;
        let max_bytes = self.config.demuxer_max_bytes.to_string();
        self.set_option_string("demuxer-max-bytes", &max_bytes)?;

        if self
            .set_option_string("af", &self.active_audio_filter.clone())
            .is_err()
        {
            self.active_audio_filter = "scaletempo".to_owned();
            self.set_option_string("af", "scaletempo")?;
        }

        self.set_option_string("hls-bitrate", hls_bitrate_for_cap(self.abr_cap))?;
        Ok(())
    }

    pub fn set_option_string(&self, name: &str, value: &str) -> Result<(), MpvError> {
        let cname = cstr(name)?;
        let cval = cstr(value)?;
        check_rc(unsafe { tvos_mpv_set_option_string(self.handle, cname.as_ptr(), cval.as_ptr()) })
    }

    pub fn set_property_string(&self, name: &str, value: &str) -> Result<(), MpvError> {
        let cname = cstr(name)?;
        let cval = cstr(value)?;
        check_rc(unsafe {
            tvos_mpv_set_property_string(self.handle, cname.as_ptr(), cval.as_ptr())
        })
    }

    pub fn get_string_property(&self, name: &str) -> Result<String, MpvError> {
        let cname = cstr(name)?;
        let raw = unsafe { tvos_mpv_get_property_string(self.handle, cname.as_ptr()) };
        if raw.is_null() {
            return Err(MpvError::MpvCode {
                code: -10,
                message: format!("property '{name}' unavailable"),
            });
        }
        let val = unsafe { CStr::from_ptr(raw).to_string_lossy().into_owned() };
        unsafe { tvos_mpv_free_string(raw) };
        Ok(val)
    }

    pub fn get_double_property(&self, name: &str) -> Result<f64, MpvError> {
        let cname = cstr(name)?;
        let mut out: c_double = 0.0;
        check_rc(unsafe { tvos_mpv_get_double(self.handle, cname.as_ptr(), &mut out) })?;
        Ok(out)
    }

    pub fn set_double_property(&self, name: &str, value: f64) -> Result<(), MpvError> {
        let cname = cstr(name)?;
        check_rc(unsafe { tvos_mpv_set_double(self.handle, cname.as_ptr(), value) })
    }

    pub fn get_flag_property(&self, name: &str) -> Result<bool, MpvError> {
        let cname = cstr(name)?;
        let mut out: c_int = 0;
        check_rc(unsafe { tvos_mpv_get_flag(self.handle, cname.as_ptr(), &mut out) })?;
        Ok(out != 0)
    }

    pub fn set_flag_property(&self, name: &str, value: bool) -> Result<(), MpvError> {
        let cname = cstr(name)?;
        check_rc(unsafe { tvos_mpv_set_flag(self.handle, cname.as_ptr(), i32::from(value)) })
    }

    pub fn command(&self, args: &[&str]) -> Result<(), MpvError> {
        let cstrings: Vec<CString> = args
            .iter()
            .map(|a| cstr(a))
            .collect::<Result<Vec<_>, _>>()?;
        let mut ptrs: Vec<*const c_char> = cstrings.iter().map(|s| s.as_ptr()).collect();
        ptrs.push(ptr::null());
        check_rc(unsafe { tvos_mpv_command(self.handle, ptrs.as_ptr()) })
    }

    /// Loads a media URL without logging URLs or header secrets.
    pub fn load_url(
        &mut self,
        url: &str,
        headers: &[(&str, &str)],
        start_ms: Option<i64>,
    ) -> Result<(), MpvError> {
        if !headers.is_empty() {
            let formatted: Vec<String> =
                headers.iter().map(|(k, v)| format!("{k}: {v}")).collect();
            let joined = formatted.join(",");
            self.set_property_string("http-header-fields", &joined)?;
        }
        if let Some(ms) = start_ms.filter(|&v| v > 0) {
            let sec = format!("+{:.3}", ms as f64 / 1000.0);
            self.set_property_string("start", &sec)?;
        } else {
            let _ = self.set_property_string("start", "none");
        }
        self.command(&["loadfile", url, "replace"])?;
        self.media_loaded = true;
        self.last_seek_ms = Some(start_ms.unwrap_or(0).max(0));
        Ok(())
    }

    pub fn seek_ms(&mut self, target_ms: i64) -> Result<(), MpvError> {
        let clamped = target_ms.max(0);
        self.last_seek_ms = Some(clamped);
        if self.media_loaded {
            let sec = format!("{:.3}", clamped as f64 / 1000.0);
            self.command(&["seek", &sec, "absolute"])?;
        }
        Ok(())
    }

    pub fn set_speed(&mut self, speed: f64) -> Result<(), MpvError> {
        if !speed.is_finite() || speed <= 0.0 {
            return Err(MpvError::MpvCode {
                code: -4,
                message: format!("invalid playback speed: {speed}"),
            });
        }
        self.set_double_property("speed", speed)?;
        self.speed = speed;
        self.apply_speed_policy(speed)?;
        Ok(())
    }

    fn apply_speed_policy(&mut self, speed: f64) -> Result<(), MpvError> {
        if speed > HIGH_SPEED_THRESHOLD {
            self.abr_cap = AbrCap::P720;
            self.high_speed_offload = true;
            self.set_property_string("hls-bitrate", P720_HLS_BITRATE_CAP)?;
            self.set_property_string("framedrop", "vo")?;
            self.set_property_string("vd-lavc-skiploopfilter", "nonref")?;
            self.set_property_string("vd-lavc-skipframe", "nonref")?;
        } else {
            self.abr_cap = self.config.base_quality_cap;
            self.high_speed_offload = false;
            self.set_property_string("hls-bitrate", hls_bitrate_for_cap(self.abr_cap))?;
            self.set_property_string("framedrop", "no")?;
            self.set_property_string("vd-lavc-skiploopfilter", "default")?;
            self.set_property_string("vd-lavc-skipframe", "default")?;
        }
        Ok(())
    }

    pub fn set_base_quality_cap(&mut self, cap: AbrCap) -> Result<(), MpvError> {
        self.config.base_quality_cap = cap;
        self.apply_speed_policy(self.speed)
    }

    pub fn set_paused(&mut self, paused: bool) -> Result<(), MpvError> {
        self.set_flag_property("pause", paused)?;
        self.paused = paused;
        Ok(())
    }

    pub fn set_volume(&mut self, volume: u8) -> Result<(), MpvError> {
        let clamped = volume.min(100);
        self.set_double_property("volume", f64::from(clamped))?;
        self.volume = clamped;
        Ok(())
    }

    pub fn set_muted(&mut self, muted: bool) -> Result<(), MpvError> {
        self.set_flag_property("mute", muted)?;
        self.muted = muted;
        Ok(())
    }

    pub fn stop(&mut self) -> Result<(), MpvError> {
        self.command(&["stop"])?;
        self.media_loaded = false;
        self.paused = false;
        self.last_seek_ms = None;
        Ok(())
    }

    pub fn clear_seek_position(&mut self) {
        self.last_seek_ms = None;
    }

    pub fn reset_session(&mut self) {
        if self.media_loaded {
            let _ = self.command(&["stop"]);
            self.media_loaded = false;
        }
        self.paused = false;
        self.last_seek_ms = None;
    }

    pub fn position_ms(&self) -> Option<i64> {
        self.get_double_property("time-pos")
            .ok()
            .filter(|v| v.is_finite() && *v >= 0.0)
            .map(|sec| (sec * 1000.0).round() as i64)
            .or(self.last_seek_ms)
    }

    pub fn duration_ms(&self) -> Option<i64> {
        self.get_double_property("duration")
            .ok()
            .filter(|v| v.is_finite() && *v >= 0.0)
            .map(|sec| (sec * 1000.0).round() as i64)
    }

    pub fn speed(&self) -> f64 {
        self.get_double_property("speed").unwrap_or(self.speed)
    }

    pub const fn abr_cap(&self) -> AbrCap {
        self.abr_cap
    }

    pub const fn base_quality_cap(&self) -> AbrCap {
        self.config.base_quality_cap
    }

    pub const fn high_speed_offload(&self) -> bool {
        self.high_speed_offload
    }

    pub fn active_audio_filter(&self) -> &str {
        &self.active_audio_filter
    }

    pub const fn is_headless(&self) -> bool {
        self.config.headless
    }

    pub const fn is_media_loaded(&self) -> bool {
        self.media_loaded
    }

    pub fn has_render_context(&self) -> bool {
        !self.render_ctx.is_null()
    }

    /// Initializes the `libmpv` OpenGL render context inside the caller's current EGL context.
    ///
    /// # Safety
    /// The caller must ensure an OpenGL / OpenGL ES context is current on this thread and
    /// `get_proc_address` remains valid for the lifetime of the render context.
    pub unsafe fn init_opengl_render_context(
        &mut self,
        get_proc_address: MpvGetProcAddressFn,
        get_proc_address_ctx: *mut c_void,
    ) -> Result<(), MpvError> {
        self.destroy_render_context();
        let mut render_ctx: *mut MpvRenderContext = ptr::null_mut();
        let rc = unsafe {
            tvos_mpv_render_context_create(
                self.handle,
                get_proc_address,
                get_proc_address_ctx,
                &mut render_ctx,
            )
        };
        check_rc(rc)?;
        if render_ctx.is_null() {
            return Err(MpvError::RenderContextNotInitialized);
        }
        self.render_ctx = render_ctx;
        Ok(())
    }

    /// Renders the current video frame into the target OpenGL framebuffer object (`fbo`).
    pub fn render_to_fbo(
        &self,
        fbo: i32,
        width: i32,
        height: i32,
        flip_y: bool,
    ) -> Result<(), MpvError> {
        if self.render_ctx.is_null() {
            return Err(MpvError::RenderContextNotInitialized);
        }
        let rc = unsafe {
            tvos_mpv_render_context_render(
                self.render_ctx,
                fbo,
                width,
                height,
                i32::from(flip_y),
            )
        };
        check_rc(rc)
    }

    /// Queries `mpv_render_context_update` bitflags (non-zero `MPV_RENDER_UPDATE_FRAME` means redraw).
    pub fn render_context_update(&self) -> u64 {
        if self.render_ctx.is_null() {
            return 0;
        }
        unsafe { tvos_mpv_render_context_update(self.render_ctx) }
    }

    /// Reports buffer swap completion to `libmpv` for frame timing.
    pub fn report_render_swap(&self) {
        if !self.render_ctx.is_null() {
            unsafe { tvos_mpv_render_context_report_swap(self.render_ctx) };
        }
    }

    /// Frees the `libmpv` OpenGL render context safely before tearing down the `mpv_handle`.
    pub fn destroy_render_context(&mut self) {
        if !self.render_ctx.is_null() {
            unsafe { tvos_mpv_render_context_free(self.render_ctx) };
            self.render_ctx = ptr::null_mut();
        }
    }

    pub fn poll_event(&self) -> MpvEventKind {
        let mut reason: c_int = 0;
        let mut error: c_int = 0;
        let id = unsafe { tvos_mpv_poll_event(self.handle, &mut reason, &mut error) };
        match id {
            0 => MpvEventKind::None,
            1 => MpvEventKind::Shutdown,
            6 => MpvEventKind::StartFile,
            7 => MpvEventKind::EndFile { reason, error },
            8 => MpvEventKind::FileLoaded,
            20 => MpvEventKind::Seek,
            21 => MpvEventKind::PlaybackRestart,
            other => MpvEventKind::Other(other),
        }
    }
}

impl Drop for MpvEngine {
    fn drop(&mut self) {
        self.destroy_render_context();
        if !self.handle.is_null() {
            unsafe { tvos_mpv_destroy(self.handle) };
            self.handle = ptr::null_mut();
        }
    }
}
