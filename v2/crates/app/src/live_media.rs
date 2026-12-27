//! Live media playback port, `libmpv` adapter, and hardware input defaults.

use std::sync::{Arc, Mutex};
use contracts::common::PlaybackGen;
use hal_cec::{CecInputPort, FakeCecInput, LinuxCecInput, DEFAULT_CEC_DEVICE};
use hal_input::{EvdevInputPort, FakeEvdevInput, LinuxEvdevInput};
use player_mpv::MpvDriver;

const DEFAULT_EVDEV_DEVICE: &str = "/dev/input/event0";

/// Injectable media playback port used by `LiveRuntime`.
pub trait LiveMediaPort: Send + Sync {
    fn load_url(&self, url: &str, gen: PlaybackGen) -> Result<(), String>;
    fn set_paused(&self, paused: bool) -> Result<(), String>;
    fn stop_nonblocking(&self) -> Result<(), String>;
    fn set_volume(&self, volume: u8) -> Result<(), String>;
    fn set_muted(&self, muted: bool) -> Result<(), String>;
}

/// Graceful no-op [`LiveMediaPort`] used when `libmpv.so.2` is absent.
#[derive(Debug, Default)]
pub struct NoopLiveMediaPort;

impl LiveMediaPort for NoopLiveMediaPort {
    fn load_url(&self, _url: &str, _gen: PlaybackGen) -> Result<(), String> { Ok(()) }
    fn set_paused(&self, _paused: bool) -> Result<(), String> { Ok(()) }
    fn stop_nonblocking(&self) -> Result<(), String> { Ok(()) }
    fn set_volume(&self, _volume: u8) -> Result<(), String> { Ok(()) }
    fn set_muted(&self, _muted: bool) -> Result<(), String> { Ok(()) }
}

/// Real [`LiveMediaPort`] adapter backed by `player_mpv::LibMpvDriver`.
#[cfg(unix)]
pub struct LibMpvLiveMediaPort {
    driver: Mutex<player_mpv::LibMpvDriver>,
}

#[cfg(unix)]
impl LibMpvLiveMediaPort {
    pub fn new(driver: player_mpv::LibMpvDriver) -> Self {
        Self { driver: Mutex::new(driver) }
    }
}

#[cfg(unix)]
impl LiveMediaPort for LibMpvLiveMediaPort {
    fn load_url(&self, url: &str, _gen: PlaybackGen) -> Result<(), String> {
        self.driver.lock().unwrap_or_else(|e| e.into_inner()).load_file(url).map_err(|e| e.to_string())
    }
    fn set_paused(&self, paused: bool) -> Result<(), String> {
        self.driver.lock().unwrap_or_else(|e| e.into_inner()).set_paused(paused).map_err(|e| e.to_string())
    }
    fn stop_nonblocking(&self) -> Result<(), String> {
        self.driver.lock().unwrap_or_else(|e| e.into_inner()).stop_nonblocking().map_err(|e| e.to_string())
    }
    fn set_volume(&self, volume: u8) -> Result<(), String> {
        self.driver.lock().unwrap_or_else(|e| e.into_inner()).set_volume(volume.min(100)).map_err(|e| e.to_string())
    }
    fn set_muted(&self, muted: bool) -> Result<(), String> {
        self.driver.lock().unwrap_or_else(|e| e.into_inner()).set_muted(muted).map_err(|e| e.to_string())
    }
}

/// Opens `LibMpvDriver::open_default()`, falling back to [`NoopLiveMediaPort`].
pub fn open_default_media_port() -> Arc<dyn LiveMediaPort> {
    #[cfg(unix)]
    if let Ok(driver) = player_mpv::LibMpvDriver::open_default() {
        return Arc::new(LibMpvLiveMediaPort::new(driver));
    }
    Arc::new(NoopLiveMediaPort)
}

/// Probes `ZEPHYR_CEC_DEVICE` (or `DEFAULT_CEC_DEVICE`), degrading to unavailable.
pub fn open_default_cec_port() -> Arc<dyn CecInputPort> {
    let path = std::env::var_os("ZEPHYR_CEC_DEVICE")
        .unwrap_or_else(|| std::ffi::OsString::from(DEFAULT_CEC_DEVICE));
    match LinuxCecInput::probe(path) {
        Ok(cec) => Arc::new(cec),
        Err(err) => Arc::new(FakeCecInput::unavailable(err.to_string())),
    }
}

/// Opens default Linux `evdev` device, degrading to an empty fake if absent.
pub fn open_default_evdev_port() -> Arc<dyn EvdevInputPort> {
    match LinuxEvdevInput::open(DEFAULT_EVDEV_DEVICE) {
        Ok(evdev) => Arc::new(evdev),
        Err(_) => Arc::new(FakeEvdevInput::new()),
    }
}
