use std::path::Path;
use std::process::Command;
use std::sync::Mutex;

use tvos_protocol::CecPowerState;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CecError {
    #[error("HDMI-CEC unavailable: {0}")]
    Unavailable(String),
}

pub fn build_cec_standby_cmd(device: &str) -> Vec<String> {
    vec![
        "cec-ctl".to_owned(),
        "-d".to_owned(),
        device.to_owned(),
        "--to".to_owned(),
        "0".to_owned(),
        "--standby".to_owned(),
    ]
}

pub fn build_cec_wake_cmd(device: &str) -> Vec<String> {
    vec![
        "cec-ctl".to_owned(),
        "-d".to_owned(),
        device.to_owned(),
        "--to".to_owned(),
        "0".to_owned(),
        "--image-view-on".to_owned(),
    ]
}

pub fn build_cec_active_source_cmd(device: &str) -> Vec<String> {
    vec![
        "cec-ctl".to_owned(),
        "-d".to_owned(),
        device.to_owned(),
        "--active-source".to_owned(),
        "phys-addr=1.0.0.0".to_owned(),
    ]
}

pub trait CecController: Send + Sync {
    fn power_state(&self) -> CecPowerState;
    fn standby(&self) -> Result<CecPowerState, CecError>;
    fn wake(&self) -> Result<CecPowerState, CecError>;
    fn set_active_source(&self) -> Result<(), CecError>;
}

/// Real `/dev/cec0` + `cec-ctl` controller.
#[derive(Debug)]
pub struct LinuxCecController {
    device_path: String,
    state: Mutex<CecPowerState>,
}

impl LinuxCecController {
    pub fn new(device_path: impl Into<String>) -> Self {
        Self {
            device_path: device_path.into(),
            state: Mutex::new(CecPowerState::Unknown),
        }
    }

    pub fn device_path(&self) -> &str {
        &self.device_path
    }

    fn run_cec_cmd(&self, cmd: &[String]) -> Result<(), CecError> {
        if !Path::new(&self.device_path).exists() {
            return Err(CecError::Unavailable(format!(
                "{} does not exist",
                self.device_path
            )));
        }
        let (prog, args) = cmd
            .split_first()
            .ok_or_else(|| CecError::Unavailable("empty command".into()))?;
        let out = Command::new(prog)
            .args(args)
            .output()
            .map_err(|e| CecError::Unavailable(e.to_string()))?;
        if !out.status.success() {
            return Err(CecError::Unavailable(
                String::from_utf8_lossy(&out.stderr).into_owned(),
            ));
        }
        Ok(())
    }
}

impl Default for LinuxCecController {
    fn default() -> Self {
        Self::new("/dev/cec0")
    }
}

impl CecController for LinuxCecController {
    fn power_state(&self) -> CecPowerState {
        self.state.lock().map(|g| *g).unwrap_or(CecPowerState::Unknown)
    }

    fn standby(&self) -> Result<CecPowerState, CecError> {
        self.run_cec_cmd(&build_cec_standby_cmd(&self.device_path))?;
        if let Ok(mut g) = self.state.lock() {
            *g = CecPowerState::Standby;
        }
        Ok(CecPowerState::Standby)
    }

    fn wake(&self) -> Result<CecPowerState, CecError> {
        self.run_cec_cmd(&build_cec_wake_cmd(&self.device_path))?;
        if let Ok(mut g) = self.state.lock() {
            *g = CecPowerState::On;
        }
        Ok(CecPowerState::On)
    }

    fn set_active_source(&self) -> Result<(), CecError> {
        self.run_cec_cmd(&build_cec_active_source_cmd(&self.device_path))
    }
}

/// Deterministic headless CEC mock for WSL2 tests.
#[derive(Debug)]
pub struct MockCecController {
    inner: Mutex<MockCecState>,
}

#[derive(Debug)]
struct MockCecState {
    power: CecPowerState,
    available: bool,
    history: Vec<&'static str>,
}

impl MockCecController {
    pub fn new(initial: CecPowerState) -> Self {
        Self {
            inner: Mutex::new(MockCecState {
                power: initial,
                available: true,
                history: Vec::new(),
            }),
        }
    }

    pub fn set_available(&self, available: bool) {
        if let Ok(mut g) = self.inner.lock() {
            g.available = available;
        }
    }

    pub fn history(&self) -> Vec<&'static str> {
        self.inner
            .lock()
            .map(|g| g.history.clone())
            .unwrap_or_default()
    }
}

impl Default for MockCecController {
    fn default() -> Self {
        Self::new(CecPowerState::On)
    }
}

impl CecController for MockCecController {
    fn power_state(&self) -> CecPowerState {
        self.inner
            .lock()
            .map(|g| g.power)
            .unwrap_or(CecPowerState::Unknown)
    }

    fn standby(&self) -> Result<CecPowerState, CecError> {
        let mut g = self
            .inner
            .lock()
            .map_err(|_| CecError::Unavailable("mock lock poisoned".into()))?;
        if !g.available {
            return Err(CecError::Unavailable("mock CEC disabled".into()));
        }
        g.power = CecPowerState::Standby;
        g.history.push("standby");
        Ok(CecPowerState::Standby)
    }

    fn wake(&self) -> Result<CecPowerState, CecError> {
        let mut g = self
            .inner
            .lock()
            .map_err(|_| CecError::Unavailable("mock lock poisoned".into()))?;
        if !g.available {
            return Err(CecError::Unavailable("mock CEC disabled".into()));
        }
        g.power = CecPowerState::On;
        g.history.push("wake");
        Ok(CecPowerState::On)
    }

    fn set_active_source(&self) -> Result<(), CecError> {
        let mut g = self
            .inner
            .lock()
            .map_err(|_| CecError::Unavailable("mock lock poisoned".into()))?;
        if !g.available {
            return Err(CecError::Unavailable("mock CEC disabled".into()));
        }
        g.history.push("active_source");
        Ok(())
    }
}
