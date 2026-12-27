//! Media playback port and default hardware input/media backend constructors.
use std::ffi::OsString;
use std::sync::Arc;
#[cfg(unix)]
use std::sync::Mutex;
use contracts::common::PlaybackGen;
use hal_cec::{CecInputPort, FakeCecInput, LinuxCecInput, DEFAULT_CEC_DEVICE};
use hal_input::{EvdevInputPort, FakeEvdevInput, LinuxEvdevInput};
#[cfg(unix)]
use player_mpv::{LibMpvDriver, MpvDriver};

/// Thread-safe media playback port injected into [`crate::LiveRuntime`].
pub trait LiveMediaPort: Send + Sync {
    fn load_url(&self, url: &str, gen: PlaybackGen) -> Result<(), String>;
    fn set_paused(&self, paused: bool) -> Result<(), String>;
    fn stop_nonblocking(&self) -> Result<(), String>;
    fn set_volume(&self, volume: u8) -> Result<(), String>;
    fn set_muted(&self, muted: bool) -> Result<(), String>;
}

/// No-op [`LiveMediaPort`] fallback when `libmpv.so.2` is absent on the host.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopLiveMediaPort;

impl LiveMediaPort for NoopLiveMediaPort {
    fn load_url(&self, _url: &str, _gen: PlaybackGen) -> Result<(), String> { Ok(()) }
    fn set_paused(&self, _paused: bool) -> Result<(), String> { Ok(()) }
    fn stop_nonblocking(&self) -> Result<(), String> { Ok(()) }
    fn set_volume(&self, _volume: u8) -> Result<(), String> { Ok(()) }
    fn set_muted(&self, _muted: bool) -> Result<(), String> { Ok(()) }
}

/// [`LiveMediaPort`] backed by a runtime-loaded `libmpv.so.2` handle.
#[cfg(unix)]
pub struct LibMpvLiveMediaPort {
    driver: Mutex<LibMpvDriver>,
}

#[cfg(unix)]
impl LibMpvLiveMediaPort {
    pub fn open_default() -> Result<Self, String> {
        LibMpvDriver::open_default()
            .map(|driver| Self { driver: Mutex::new(driver) })
            .map_err(|err| format!("libmpv unavailable: {err}"))
    }
    fn with_driver<T>(&self, op: &str, f: impl FnOnce(&mut LibMpvDriver) -> Result<T, player_mpv::MpvError>) -> Result<T, String> {
        let mut guard = self.driver.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut guard).map_err(|err| format!("libmpv {op} failed: {err}"))
    }
}

#[cfg(unix)]
impl LiveMediaPort for LibMpvLiveMediaPort {
    fn load_url(&self, url: &str, gen: PlaybackGen) -> Result<(), String> { self.with_driver("load_url", |d| d.load_file_for_gen(url, gen)) }
    fn set_paused(&self, paused: bool) -> Result<(), String> { self.with_driver("set_paused", |d| d.set_paused(paused)) }
    fn stop_nonblocking(&self) -> Result<(), String> { self.with_driver("stop_nonblocking", |d| d.stop_nonblocking()) }
    fn set_volume(&self, volume: u8) -> Result<(), String> { self.with_driver("set_volume", |d| d.set_volume(volume)) }
    fn set_muted(&self, muted: bool) -> Result<(), String> { self.with_driver("set_muted", |d| d.set_muted(muted)) }
}

pub(crate) fn open_default_media_port() -> Arc<dyn LiveMediaPort> {
    #[cfg(unix)]
    match LibMpvLiveMediaPort::open_default() {
        Ok(port) => return Arc::new(port),
        Err(err) => eprintln!("warning: {err}; falling back to NoopLiveMediaPort"),
    }
    Arc::new(NoopLiveMediaPort)
}

pub(crate) fn open_default_cec_port() -> Arc<dyn CecInputPort> {
    let path = std::env::var_os("ZEPHYR_CEC_DEVICE").filter(|v| !v.is_empty()).unwrap_or_else(|| OsString::from(DEFAULT_CEC_DEVICE));
    LinuxCecInput::open(path).map(|c| Arc::new(c) as Arc<dyn CecInputPort>).unwrap_or_else(|e| Arc::new(FakeCecInput::unavailable(e.to_string())))
}

pub(crate) fn open_default_evdev_port() -> Arc<dyn EvdevInputPort> {
    LinuxEvdevInput::open_default().map(|e| Arc::new(e) as Arc<dyn EvdevInputPort>).unwrap_or_else(|_| Arc::new(FakeEvdevInput::new()))
}
