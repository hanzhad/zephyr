use std::ffi::CStr;
use std::os::raw::{c_char, c_int};
use std::process::Command;
use std::sync::{Mutex, Once};

use tvos_protocol::AudioOutput;

pub const PIPEWIRE_SAMPLE_RATE_HZ: u32 = 48_000;
pub const PIPEWIRE_QUANTUM: u32 = 1024;
pub const PIPEWIRE_MIN_QUANTUM: u32 = 512;
pub const PIPEWIRE_MAX_QUANTUM: u32 = 2048;

unsafe extern "C" {
    fn tvos_pw_init() -> c_int;
    fn tvos_pw_library_version() -> *const c_char;
    fn tvos_pw_headers_version() -> *const c_char;
}

static PW_INIT_ONCE: Once = Once::new();

/// Initializes `libpipewire-0.3` once and returns `true` on success.
pub fn init_pipewire() -> bool {
    let mut ok = true;
    PW_INIT_ONCE.call_once(|| {
        ok = unsafe { tvos_pw_init() == 0 };
    });
    ok
}

/// Returns the linked `libpipewire-0.3` runtime library version string.
pub fn pipewire_library_version() -> String {
    init_pipewire();
    unsafe {
        let ptr = tvos_pw_library_version();
        if ptr.is_null() {
            String::new()
        } else {
            CStr::from_ptr(ptr).to_string_lossy().into_owned()
        }
    }
}

/// Returns the compiled PipeWire header version string.
pub fn pipewire_headers_version() -> String {
    unsafe {
        let ptr = tvos_pw_headers_version();
        if ptr.is_null() {
            String::new()
        } else {
            CStr::from_ptr(ptr).to_string_lossy().into_owned()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SinkKind {
    Hdmi,
    Headphones,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WpctlSink {
    pub id: u32,
    pub name: String,
    pub is_default: bool,
    pub kind: SinkKind,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PipeWireError {
    #[error("wpctl command failed: {0}")]
    CommandFailed(String),
    #[error("no PipeWire sink found for output {0:?}")]
    SinkNotFound(AudioOutput),
}

fn classify_sink(name: &str) -> SinkKind {
    let lower = name.to_ascii_lowercase();
    if lower.contains("hdmi") || lower.contains("vc4") {
        return SinkKind::Hdmi;
    }
    if !lower.contains("digital")
        && (lower.contains("headphones")
            || lower.contains("bcm2835")
            || lower.contains("analog")
            || lower.contains("mailbox")
            || lower.contains("built-in audio stereo"))
    {
        return SinkKind::Headphones;
    }
    SinkKind::Other
}

fn strip_vol_suffix(s: &str) -> String {
    if let Some(idx) = s.rfind("[vol:")
        && s[idx..].contains(']')
    {
        return s[..idx].trim().to_owned();
    }
    s.trim().to_owned()
}

/// Parses the `Audio -> Sinks:` section of `wpctl status` output (ported from `mediastick_audio.py`).
pub fn parse_wpctl_sinks(status_text: &str) -> Vec<WpctlSink> {
    if status_text.is_empty() {
        return Vec::new();
    }

    let mut sinks = Vec::new();
    let mut in_audio = false;
    let mut in_sinks = false;

    const STOP_PREFIXES: [&str; 6] = [
        "Sources:",
        "Filters:",
        "Streams:",
        "Devices:",
        "Video",
        "Settings",
    ];

    for raw_line in status_text.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let first_char = raw_line.chars().next().unwrap_or(' ');
        if !matches!(first_char, ' ' | '\t' | '│' | '├' | '└' | '─') {
            in_audio = trimmed == "Audio";
            in_sinks = false;
            continue;
        }
        if !in_audio {
            continue;
        }
        let clean = raw_line.trim_start_matches([' ', '\t', '│', '├', '└', '─']);
        if clean.starts_with("Sinks:") {
            in_sinks = true;
            continue;
        }
        if in_sinks && STOP_PREFIXES.iter().any(|p| clean.starts_with(p)) {
            in_sinks = false;
            continue;
        }
        if !in_sinks {
            continue;
        }

        let (is_default, rest) = if let Some(r) = clean.strip_prefix('*') {
            (true, r.trim_start())
        } else {
            (false, clean)
        };
        if let Some((id_part, name_part)) = rest.split_once('.')
            && let Ok(id) = id_part.trim().parse::<u32>()
        {
            let name = strip_vol_suffix(name_part);
            let kind = classify_sink(&name);
            sinks.push(WpctlSink {
                id,
                name,
                is_default,
                kind,
            });
        }
    }

    sinks
}

/// Picks the first sink matching `AudioOutput::Hdmi` or `AudioOutput::Headphones`.
pub fn pick_sink_id(sinks: &[WpctlSink], output: AudioOutput) -> Option<u32> {
    let target = match output {
        AudioOutput::Hdmi => SinkKind::Hdmi,
        AudioOutput::Headphones => SinkKind::Headphones,
    };
    sinks.iter().find(|s| s.kind == target).map(|s| s.id)
}

pub fn build_set_default_cmd(sink_id: u32) -> Vec<String> {
    vec![
        "wpctl".to_owned(),
        "set-default".to_owned(),
        sink_id.to_string(),
    ]
}

pub fn build_set_volume_cmd(sink_id: u32, volume: f32) -> Vec<String> {
    vec![
        "wpctl".to_owned(),
        "set-volume".to_owned(),
        sink_id.to_string(),
        format!("{volume:.2}"),
    ]
}

pub fn build_clock_rate_cmd(sample_rate_hz: u32) -> Vec<String> {
    vec![
        "pw-metadata".to_owned(),
        "-n".to_owned(),
        "settings".to_owned(),
        "0".to_owned(),
        "clock.force-rate".to_owned(),
        sample_rate_hz.to_string(),
    ]
}

pub fn build_clock_quantum_cmd(quantum: u32) -> Vec<String> {
    vec![
        "pw-metadata".to_owned(),
        "-n".to_owned(),
        "settings".to_owned(),
        "0".to_owned(),
        "clock.force-quantum".to_owned(),
        quantum.to_string(),
    ]
}

pub trait AudioSwitchBackend: Send + Sync {
    fn wpctl_status(&self) -> Result<String, PipeWireError>;
    fn run_command(&self, args: &[String]) -> Result<(), PipeWireError>;
}

/// Real `wpctl` / `pw-metadata` backend invoking system binaries.
#[derive(Debug, Default)]
pub struct WpctlAudioBackend;

impl AudioSwitchBackend for WpctlAudioBackend {
    fn wpctl_status(&self) -> Result<String, PipeWireError> {
        let out = Command::new("wpctl")
            .arg("status")
            .output()
            .map_err(|e| PipeWireError::CommandFailed(e.to_string()))?;
        if !out.status.success() {
            return Err(PipeWireError::CommandFailed(
                String::from_utf8_lossy(&out.stderr).into_owned(),
            ));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    fn run_command(&self, args: &[String]) -> Result<(), PipeWireError> {
        let (prog, rest) = args
            .split_first()
            .ok_or_else(|| PipeWireError::CommandFailed("empty command".into()))?;
        let out = Command::new(prog)
            .args(rest)
            .output()
            .map_err(|e| PipeWireError::CommandFailed(e.to_string()))?;
        if !out.status.success() {
            return Err(PipeWireError::CommandFailed(
                String::from_utf8_lossy(&out.stderr).into_owned(),
            ));
        }
        Ok(())
    }
}

/// Deterministic in-memory mock backend for headless WSL2 tests.
#[derive(Debug)]
pub struct MockAudioBackend {
    inner: Mutex<MockAudioState>,
}

#[derive(Debug)]
struct MockAudioState {
    status_text: String,
    commands: Vec<Vec<String>>,
    fail_status: bool,
}

impl MockAudioBackend {
    pub fn with_pi_sinks() -> Self {
        let sample = "\
PipeWire 'pipewire-0' [1.0.5, media@mediastick, cookie:2948104]
Audio
 ├─ Devices:
 │      42. Built-in Audio                      [alsa]
 ├─ Sinks:
 │  *   47. Built-in Audio Stereo               [vol: 0.40]
 │      48. Built-in Audio Digital Stereo (HDMI) [vol: 0.40]
 ├─ Sources:
 │      49. Built-in Audio Analog Mono          [vol: 1.00]
";
        Self::new(sample)
    }

    pub fn new(status_text: &str) -> Self {
        Self {
            inner: Mutex::new(MockAudioState {
                status_text: status_text.to_owned(),
                commands: Vec::new(),
                fail_status: false,
            }),
        }
    }

    pub fn set_fail_status(&self, fail: bool) {
        if let Ok(mut g) = self.inner.lock() {
            g.fail_status = fail;
        }
    }

    pub fn commands(&self) -> Vec<Vec<String>> {
        self.inner
            .lock()
            .map(|g| g.commands.clone())
            .unwrap_or_default()
    }
}

impl AudioSwitchBackend for MockAudioBackend {
    fn wpctl_status(&self) -> Result<String, PipeWireError> {
        let guard = self
            .inner
            .lock()
            .map_err(|_| PipeWireError::CommandFailed("mock lock poisoned".into()))?;
        if guard.fail_status {
            return Err(PipeWireError::CommandFailed("mock wpctl unavailable".into()));
        }
        Ok(guard.status_text.clone())
    }

    fn run_command(&self, args: &[String]) -> Result<(), PipeWireError> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| PipeWireError::CommandFailed("mock lock poisoned".into()))?;
        guard.commands.push(args.to_vec());
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioSwitchOutcome {
    pub output: AudioOutput,
    pub sink_id: u32,
    pub sample_rate_hz: u32,
    pub quantum: u32,
}

/// PipeWire audio controller linking `libpipewire-0.3` and switching `hdmi`/`headphones`
/// at `48 kHz` `quantum = 1024`.
pub struct PipeWireController<B: AudioSwitchBackend> {
    backend: B,
    current_output: Mutex<AudioOutput>,
}

impl<B: AudioSwitchBackend> PipeWireController<B> {
    pub fn new(backend: B) -> Self {
        init_pipewire();
        Self {
            backend,
            current_output: Mutex::new(AudioOutput::Hdmi),
        }
    }

    pub fn library_version(&self) -> String {
        pipewire_library_version()
    }

    pub fn headers_version(&self) -> String {
        pipewire_headers_version()
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }

    pub fn current_output(&self) -> AudioOutput {
        self.current_output
            .lock()
            .map(|g| *g)
            .unwrap_or(AudioOutput::Hdmi)
    }

    pub fn apply_48khz_quantum_1024(&self) -> Result<(), PipeWireError> {
        self.backend
            .run_command(&build_clock_rate_cmd(PIPEWIRE_SAMPLE_RATE_HZ))?;
        self.backend
            .run_command(&build_clock_quantum_cmd(PIPEWIRE_QUANTUM))?;
        Ok(())
    }

    pub fn switch_output(
        &self,
        output: AudioOutput,
        ensure_full_volume: bool,
    ) -> Result<AudioSwitchOutcome, PipeWireError> {
        let status = self.backend.wpctl_status()?;
        let sinks = parse_wpctl_sinks(&status);
        let sink_id = pick_sink_id(&sinks, output).ok_or(PipeWireError::SinkNotFound(output))?;

        self.backend.run_command(&build_set_default_cmd(sink_id))?;
        if ensure_full_volume {
            self.backend
                .run_command(&build_set_volume_cmd(sink_id, 1.0))?;
        }
        self.apply_48khz_quantum_1024()?;

        if let Ok(mut guard) = self.current_output.lock() {
            *guard = output;
        }
        Ok(AudioSwitchOutcome {
            output,
            sink_id,
            sample_rate_hz: PIPEWIRE_SAMPLE_RATE_HZ,
            quantum: PIPEWIRE_QUANTUM,
        })
    }
}
