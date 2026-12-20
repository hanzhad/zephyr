use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::cec::{build_cec_standby_cmd, build_cec_wake_cmd};
use tvos_protocol::{ArbitratorError, CastOwner, CastStateSnapshot, DisplayArbitrator, WebAppName};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DisplayState {
    Shell,
    AirPlay,
    Miracast,
    WebApp,
    Standby,
}

impl DisplayState {
    pub fn from_cast_owner(owner: CastOwner) -> Self {
        match owner {
            CastOwner::Shell => Self::Shell,
            CastOwner::Airplay => Self::AirPlay,
            CastOwner::Miracast => Self::Miracast,
            CastOwner::Webapp => Self::WebApp,
            CastOwner::Standby => Self::Standby,
        }
    }

    pub fn to_cast_owner(self) -> CastOwner {
        match self {
            Self::Shell => CastOwner::Shell,
            Self::AirPlay => CastOwner::Airplay,
            Self::Miracast => CastOwner::Miracast,
            Self::WebApp => CastOwner::Webapp,
            Self::Standby => CastOwner::Standby,
        }
    }

    pub fn is_cast(self) -> bool {
        matches!(self, Self::AirPlay | Self::Miracast)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransitionAction {
    Flush,
    ReleaseDrmMaster,
    AcquireDrmMaster,
    StopUnit(String),
    DrawSplash,
    CecStandby,
    CecWake,
    KmsDpms(bool),
    SetGovernor(String),
    P2pPause,
    P2pResume,
    StartUnit(String),
    Reboot,
    Poweroff,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransitionPlan {
    pub target: DisplayState,
    pub owner: Option<String>,
    pub device_name: Option<String>,
    pub app: Option<WebAppName>,
    pub actions: Vec<TransitionAction>,
}

/// Miracast P2P listen is only safe when the main Shell is idle on screen and no hotspot runs.
pub fn is_p2p_allowed(state: DisplayState, playing: bool, hotspot_active: bool) -> bool {
    state == DisplayState::Shell && !playing && !hotspot_active
}

fn web_app_slug(app: WebAppName) -> &'static str {
    app.as_str()
}

fn web_app_unit(app: WebAppName) -> String {
    format!("web-app@{}.service", web_app_slug(app))
}

fn leave_action(state: DisplayState, app: Option<WebAppName>) -> Option<TransitionAction> {
    match state {
        DisplayState::Shell => Some(TransitionAction::ReleaseDrmMaster),
        DisplayState::WebApp => app.map(|a| TransitionAction::StopUnit(web_app_unit(a))),
        DisplayState::AirPlay | DisplayState::Miracast | DisplayState::Standby => None,
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[derive(Debug)]
struct InnerState {
    state: DisplayState,
    owner: Option<String>,
    device_name: Option<String>,
    app: Option<WebAppName>,
    since_ms: i64,
    playing: bool,
    hotspot_active: bool,
    last_plan: Option<TransitionPlan>,
}

/// Deterministic display & power-state arbitrator ported from `mediastick_display.py`,
/// implementing `tvos_protocol::DisplayArbitrator`.
#[derive(Debug)]
pub struct DisplayStateMachine {
    inner: Mutex<InnerState>,
}

impl DisplayStateMachine {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(InnerState {
                state: DisplayState::Shell,
                owner: None,
                device_name: None,
                app: None,
                since_ms: 0,
                playing: false,
                hotspot_active: false,
                last_plan: None,
            }),
        }
    }

    pub fn display_state(&self) -> DisplayState {
        self.inner.lock().map(|g| g.state).unwrap_or(DisplayState::Shell)
    }

    pub fn set_playing(&self, playing: bool) {
        if let Ok(mut g) = self.inner.lock() {
            g.playing = playing;
        }
    }

    pub fn set_hotspot_active(&self, active: bool) {
        if let Ok(mut g) = self.inner.lock() {
            g.hotspot_active = active;
        }
    }

    pub fn last_plan(&self) -> Option<TransitionPlan> {
        self.inner.lock().ok().and_then(|g| g.last_plan.clone())
    }

    pub fn plan_transition(
        &self,
        target: DisplayState,
        owner: Option<&str>,
        device_name: Option<&str>,
        app: Option<WebAppName>,
        playing_override: Option<bool>,
        hotspot_override: Option<bool>,
    ) -> Result<TransitionPlan, ArbitratorError> {
        let guard = self
            .inner
            .lock()
            .map_err(|_| ArbitratorError::InvalidTransition("arbiter lock poisoned".into()))?;
        Self::plan_from_state(&guard, target, owner, device_name, app, playing_override, hotspot_override)
    }

    pub fn plan_from(
        &self,
        from_state: DisplayState,
        from_app: Option<WebAppName>,
        target: DisplayState,
        target_app: Option<WebAppName>,
    ) -> Result<TransitionPlan, ArbitratorError> {
        let (playing, hotspot_active) = self
            .inner
            .lock()
            .map(|g| (g.playing, g.hotspot_active))
            .map_err(|_| ArbitratorError::InvalidTransition("arbiter lock poisoned".into()))?;
        let synthetic = InnerState {
            state: from_state,
            owner: None,
            device_name: None,
            app: from_app,
            since_ms: 0,
            playing,
            hotspot_active,
            last_plan: None,
        };
        Self::plan_from_state(&synthetic, target, None, None, target_app, None, None)
    }

    fn plan_from_state(
        guard: &InnerState,
        target: DisplayState,
        owner: Option<&str>,
        device_name: Option<&str>,
        app: Option<WebAppName>,
        playing_override: Option<bool>,
        hotspot_override: Option<bool>,
    ) -> Result<TransitionPlan, ArbitratorError> {
        let valid_app = if target == DisplayState::WebApp {
            Some(app.ok_or_else(|| {
                ArbitratorError::InvalidTransition("WebApp target requires app_name".into())
            })?)
        } else {
            None
        };

        let playing = playing_override.unwrap_or(guard.playing);
        let hotspot = hotspot_override.unwrap_or(guard.hotspot_active);

        if target == guard.state && (target != DisplayState::WebApp || valid_app == guard.app) {
            let kept_owner = if target == DisplayState::Shell {
                None
            } else {
                owner.map(str::to_owned).or_else(|| guard.owner.clone())
            };
            return Ok(TransitionPlan {
                target,
                owner: kept_owner,
                device_name: device_name.map(str::to_owned).or_else(|| guard.device_name.clone()),
                app: valid_app,
                actions: Vec::new(),
            });
        }

        let mut actions = Vec::new();
        let exit_action = leave_action(guard.state, guard.app);

        if target == DisplayState::Standby {
            actions.push(TransitionAction::Flush);
            if let Some(act) = exit_action {
                actions.push(act);
            }
            actions.push(TransitionAction::CecStandby);
            actions.push(TransitionAction::KmsDpms(false));
            actions.push(TransitionAction::SetGovernor("powersave".to_owned()));
            actions.push(TransitionAction::P2pPause);
            return Ok(TransitionPlan {
                target: DisplayState::Standby,
                owner: owner.map(str::to_owned),
                device_name: device_name.map(str::to_owned),
                app: None,
                actions,
            });
        }

        if guard.state == DisplayState::Standby {
            actions.push(TransitionAction::SetGovernor("ondemand".to_owned()));
            actions.push(TransitionAction::KmsDpms(true));
            actions.push(TransitionAction::CecWake);
        } else {
            if let Some(act) = exit_action {
                actions.push(act);
            }
            actions.push(TransitionAction::DrawSplash);
        }

        match target {
            DisplayState::Shell => {
                actions.push(TransitionAction::AcquireDrmMaster);
                if is_p2p_allowed(DisplayState::Shell, playing, hotspot) {
                    actions.push(TransitionAction::P2pResume);
                }
            }
            DisplayState::WebApp => {
                if let Some(a) = valid_app {
                    actions.push(TransitionAction::StartUnit(web_app_unit(a)));
                }
                actions.push(TransitionAction::P2pPause);
            }
            DisplayState::AirPlay | DisplayState::Miracast => {
                actions.push(TransitionAction::P2pPause);
            }
            DisplayState::Standby => unreachable!(),
        }

        Ok(TransitionPlan {
            target,
            owner: if target == DisplayState::Shell {
                None
            } else {
                owner.map(str::to_owned)
            },
            device_name: if target == DisplayState::Shell {
                None
            } else {
                device_name.map(str::to_owned)
            },
            app: valid_app,
            actions,
        })
    }

    fn apply_plan_locked(guard: &mut InnerState, plan: TransitionPlan) -> CastStateSnapshot {
        if plan.target == DisplayState::Shell {
            guard.state = DisplayState::Shell;
            guard.owner = None;
            guard.device_name = None;
            guard.app = None;
            guard.since_ms = 0;
        } else {
            let changed = guard.state != plan.target
                || guard.owner != plan.owner
                || guard.app != plan.app
                || guard.since_ms == 0;
            guard.state = plan.target;
            guard.owner = plan.owner.clone();
            guard.device_name = plan.device_name.clone();
            guard.app = plan.app;
            if changed {
                guard.since_ms = now_ms();
            }
        }
        let snap = Self::snapshot_from_guard(guard);
        guard.last_plan = Some(plan);
        snap
    }

    fn snapshot_from_guard(guard: &InnerState) -> CastStateSnapshot {
        CastStateSnapshot {
            owner: guard.state.to_cast_owner(),
            device_name: guard.device_name.clone(),
            pin_code: None,
            app_name: guard.app,
            since_ms: guard.since_ms,
        }
    }

    pub fn transition(
        &self,
        target: DisplayState,
        owner: Option<&str>,
        device_name: Option<&str>,
        app: Option<WebAppName>,
    ) -> Result<TransitionPlan, ArbitratorError> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| ArbitratorError::InvalidTransition("arbiter lock poisoned".into()))?;
        let plan =
            Self::plan_from_state(&guard, target, owner, device_name, app, None, None)?;
        Self::apply_plan_locked(&mut guard, plan.clone());
        Ok(plan)
    }

    /// Plan a display transition, execute every emitted OS action in order, and commit
    /// the new state only when all actions succeed.
    pub fn apply_transition(
        &mut self,
        target: DisplayState,
        owner: Option<&str>,
        device_name: Option<&str>,
        app: Option<WebAppName>,
        executor: &dyn DisplayOsExecutor,
    ) -> Result<TransitionPlan, TransitionApplyError> {
        let plan = self.plan_transition(target, owner, device_name, app, None, None)?;
        for (step, action) in plan.actions.iter().enumerate() {
            executor
                .execute(action)
                .map_err(|source| TransitionApplyError::Execution {
                    step,
                    action: format!("{action:?}"),
                    source,
                })?;
        }
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| ArbitratorError::InvalidTransition("arbiter lock poisoned".into()))?;
        Self::apply_plan_locked(&mut guard, plan.clone());
        Ok(plan)
    }
}

impl Default for DisplayStateMachine {
    fn default() -> Self {
        Self::new()
    }
}

impl DisplayArbitrator for DisplayStateMachine {
    fn acquire_cast(
        &self,
        owner: CastOwner,
        holder: &str,
        device_name: Option<&str>,
        app_name: Option<WebAppName>,
    ) -> Result<CastStateSnapshot, ArbitratorError> {
        let target = DisplayState::from_cast_owner(owner);
        if target == DisplayState::Shell {
            return self.release_cast(holder, false);
        }

        let mut guard = self
            .inner
            .lock()
            .map_err(|_| ArbitratorError::InvalidTransition("arbiter lock poisoned".into()))?;

        // Enforce active cast lease exclusion unless held by the same holder or entering Standby.
        if target != DisplayState::Standby
            && let Some(ref active_holder) = guard.owner
            && active_holder != holder
            && (guard.state.is_cast() || (guard.state == DisplayState::WebApp && target == DisplayState::WebApp))
        {
            return Err(ArbitratorError::Busy {
                holder: active_holder.clone(),
            });
        }

        let plan = Self::plan_from_state(
            &guard,
            target,
            Some(holder),
            device_name,
            app_name,
            None,
            None,
        )?;
        let snap = Self::apply_plan_locked(&mut guard, plan);
        tracing::debug!(?target, holder, "display lease acquired");
        Ok(snap)
    }

    fn release_cast(
        &self,
        holder: &str,
        force: bool,
    ) -> Result<CastStateSnapshot, ArbitratorError> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| ArbitratorError::InvalidTransition("arbiter lock poisoned".into()))?;

        if guard.state == DisplayState::Shell {
            return Ok(Self::snapshot_from_guard(&guard));
        }

        if !force {
            let expected = guard.owner.as_deref().unwrap_or("");
            if expected != holder {
                return Err(ArbitratorError::PermissionDenied {
                    expected: expected.to_owned(),
                    actual: holder.to_owned(),
                });
            }
        }

        let plan = Self::plan_from_state(
            &guard,
            DisplayState::Shell,
            None,
            None,
            None,
            None,
            None,
        )?;
        let snap = Self::apply_plan_locked(&mut guard, plan);
        tracing::debug!(holder, force, "display lease released to shell");
        Ok(snap)
    }

    fn current_state(&self) -> CastStateSnapshot {
        self.inner
            .lock()
            .map(|g| Self::snapshot_from_guard(&g))
            .unwrap_or_default()
    }

    fn is_p2p_allowed(&self, playing: bool, hotspot_active: bool) -> bool {
        let state = self.display_state();
        is_p2p_allowed(state, playing, hotspot_active)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DisplayOsError {
    #[error("OS action {action} failed: {message}")]
    ActionFailed { action: String, message: String },
    #[error("unsupported display OS action: {0}")]
    Unsupported(String),
    #[error("DRM master ioctl failed: {0}")]
    DrmMaster(String),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TransitionApplyError {
    #[error(transparent)]
    Arbitrator(#[from] ArbitratorError),
    #[error("OS action #{step} ({action}) failed: {source}")]
    Execution {
        step: usize,
        action: String,
        #[source]
        source: DisplayOsError,
    },
}

pub trait DisplayOsExecutor: Send + Sync {
    fn execute(&self, action: &TransitionAction) -> Result<(), DisplayOsError>;
}

pub fn parse_webapp_unit(unit: &str) -> Option<&str> {
    unit.strip_prefix("web-app@")?
        .strip_suffix(".service")
        .filter(|slug| !slug.is_empty())
}

pub fn build_webapp_launch_cmd(target_url: &str) -> Vec<String> {
    [
        "cage",
        "--",
        "chromium",
        "--kiosk",
        "--noerrdialogs",
        "--disable-infobars",
        target_url,
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}

pub fn build_p2p_cmd(iface: &str, resume: bool) -> Vec<String> {
    let verb = if resume { "p2p_listen" } else { "p2p_stop_find" };
    ["wpa_cli", "-i", iface, verb]
        .into_iter()
        .map(str::to_owned)
        .collect()
}

pub fn build_power_cmd(reboot: bool) -> Vec<String> {
    ["systemctl", if reboot { "reboot" } else { "poweroff" }]
        .into_iter()
        .map(str::to_owned)
        .collect()
}

pub fn build_splash_cmd() -> Vec<String> {
    ["plymouth", "show-splash"]
        .into_iter()
        .map(str::to_owned)
        .collect()
}

fn action_err(action: impl Into<String>, message: impl Into<String>) -> DisplayOsError {
    DisplayOsError::ActionFailed {
        action: action.into(),
        message: message.into(),
    }
}

#[cfg(target_os = "linux")]
const DRM_IOCTL_SET_MASTER: std::ffi::c_ulong = 0x641e;
#[cfg(target_os = "linux")]
const DRM_IOCTL_DROP_MASTER: std::ffi::c_ulong = 0x641f;

#[cfg(target_os = "linux")]
unsafe extern "C" {
    fn ioctl(fd: std::ffi::c_int, request: std::ffi::c_ulong, ...) -> std::ffi::c_int;
}

#[cfg(target_os = "linux")]
fn call_drm_master_ioctl(fd: std::os::fd::RawFd, acquire: bool) -> Result<(), DisplayOsError> {
    let req = if acquire { DRM_IOCTL_SET_MASTER } else { DRM_IOCTL_DROP_MASTER };
    // SAFETY: `DRM_IOCTL_SET_MASTER` and `DRM_IOCTL_DROP_MASTER` take no pointer argument.
    if unsafe { ioctl(fd, req) } < 0 {
        return Err(DisplayOsError::DrmMaster(std::io::Error::last_os_error().to_string()));
    }
    Ok(())
}

type DrmMasterHook = Arc<dyn Fn(bool) -> Result<(), DisplayOsError> + Send + Sync>;
type WebAppLauncher = Arc<dyn Fn(&str) -> Vec<String> + Send + Sync>;

/// Real Linux OS executor for DRM master handoff, sysfs DPMS/governor, CEC, P2P,
/// `cage`/Chromium WebApp child processes, splash, and `reboot`/`poweroff`.
pub struct LinuxDisplayOsExecutor {
    cec_device: String,
    p2p_iface: String,
    drm_device: PathBuf,
    drm_fd: Option<i32>,
    sysfs_drm_root: PathBuf,
    sysfs_cpu_root: PathBuf,
    drm_hook: Option<DrmMasterHook>,
    webapp_launcher: WebAppLauncher,
    children: Mutex<HashMap<String, Child>>,
}

impl std::fmt::Debug for LinuxDisplayOsExecutor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LinuxDisplayOsExecutor")
            .field("cec_device", &self.cec_device)
            .field("p2p_iface", &self.p2p_iface)
            .field("drm_device", &self.drm_device)
            .field("drm_fd", &self.drm_fd)
            .field("has_drm_hook", &self.drm_hook.is_some())
            .finish()
    }
}

impl LinuxDisplayOsExecutor {
    pub fn new() -> Self {
        Self {
            cec_device: "/dev/cec0".to_owned(),
            p2p_iface: "p2p-dev-wlan0".to_owned(),
            drm_device: PathBuf::from("/dev/dri/card0"),
            drm_fd: None,
            sysfs_drm_root: PathBuf::from("/sys/class/drm"),
            sysfs_cpu_root: PathBuf::from("/sys/devices/system/cpu"),
            drm_hook: None,
            webapp_launcher: Arc::new(|slug| build_webapp_launch_cmd(&format!("https://www.{slug}.com"))),
            children: Mutex::new(HashMap::new()),
        }
    }

    pub fn with_cec_device(mut self, path: impl Into<String>) -> Self { self.cec_device = path.into(); self }
    pub fn with_p2p_iface(mut self, iface: impl Into<String>) -> Self { self.p2p_iface = iface.into(); self }
    pub fn with_drm_device(mut self, path: impl Into<PathBuf>) -> Self { self.drm_device = path.into(); self }
    pub fn with_drm_fd(mut self, fd: i32) -> Self { self.drm_fd = Some(fd); self }
    pub fn with_sysfs_drm_root(mut self, path: impl Into<PathBuf>) -> Self { self.sysfs_drm_root = path.into(); self }
    pub fn with_sysfs_cpu_root(mut self, path: impl Into<PathBuf>) -> Self { self.sysfs_cpu_root = path.into(); self }

    pub fn with_drm_master_hook<F>(mut self, hook: F) -> Self
    where
        F: Fn(bool) -> Result<(), DisplayOsError> + Send + Sync + 'static,
    {
        self.drm_hook = Some(Arc::new(hook));
        self
    }

    pub fn with_webapp_launcher<F>(mut self, launcher: F) -> Self
    where
        F: Fn(&str) -> Vec<String> + Send + Sync + 'static,
    {
        self.webapp_launcher = Arc::new(launcher);
        self
    }

    pub fn has_running_webapp(&self, slug: &str) -> bool {
        let Ok(mut guard) = self.children.lock() else { return false };
        let running = guard
            .get_mut(slug)
            .is_some_and(|child| matches!(child.try_wait(), Ok(None)));
        if !running {
            guard.remove(slug);
        }
        running
    }

    fn set_drm_master(&self, acquire: bool) -> Result<(), DisplayOsError> {
        if let Some(ref hook) = self.drm_hook {
            return hook(acquire);
        }
        let action = if acquire { "AcquireDrmMaster" } else { "ReleaseDrmMaster" };
        let Some(fd) = self.drm_fd else {
            return Err(action_err(
                action,
                "no persistent DRM fd or drm_master_hook configured",
            ));
        };
        #[cfg(target_os = "linux")]
        {
            call_drm_master_ioctl(fd, acquire)
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (fd, acquire);
            Err(DisplayOsError::DrmMaster("DRM master ioctl requires Linux".into()))
        }
    }

    fn write_sysfs_children(
        root: &Path,
        rel_file: &str,
        payload: &str,
        action: &str,
    ) -> Result<(), DisplayOsError> {
        let mut updated = 0usize;
        let entries = fs::read_dir(root)
            .map_err(|e| action_err(action, format!("read {}: {e}", root.display())))?;
        for entry in entries.flatten() {
            let target = entry.path().join(rel_file);
            if target.is_file() {
                fs::write(&target, payload)
                    .map_err(|e| action_err(action, format!("write {}: {e}", target.display())))?;
                updated += 1;
            }
        }
        if updated == 0 {
            return Err(action_err(action, format!("no {rel_file} under {}", root.display())));
        }
        Ok(())
    }

    fn run_cmd(action: &str, cmd: &[String]) -> Result<(), DisplayOsError> {
        let (prog, args) = cmd.split_first().ok_or_else(|| action_err(action, "empty command"))?;
        let out = Command::new(prog)
            .args(args)
            .output()
            .map_err(|e| action_err(action, format!("{prog}: {e}")))?;
        if !out.status.success() {
            return Err(action_err(action, String::from_utf8_lossy(&out.stderr).trim()));
        }
        Ok(())
    }

    fn run_cec(&self, action: &str, cmd: &[String]) -> Result<(), DisplayOsError> {
        if !Path::new(&self.cec_device).exists() {
            return Err(action_err(action, format!("{} does not exist", self.cec_device)));
        }
        Self::run_cmd(action, cmd)
    }

    fn start_webapp(&self, slug: &str) -> Result<(), DisplayOsError> {
        let label = format!("StartUnit(web-app@{slug}.service)");
        let cmd = (self.webapp_launcher)(slug);
        let (prog, args) = cmd.split_first().ok_or_else(|| action_err(&label, "empty webapp command"))?;
        let child = Command::new(prog)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| action_err(&label, format!("spawn {prog}: {e}")))?;
        let mut guard = self.children.lock().map_err(|_| action_err(&label, "child map lock poisoned"))?;
        if let Some(mut prev) = guard.insert(slug.to_owned(), child) {
            let _ = prev.kill();
            let _ = prev.wait();
        }
        Ok(())
    }

    fn stop_webapp(&self, slug: &str) -> Result<(), DisplayOsError> {
        let label = format!("StopUnit(web-app@{slug}.service)");
        let existing = self
            .children
            .lock()
            .map_err(|_| action_err(&label, "child map lock poisoned"))?
            .remove(slug);
        if let Some(mut child) = existing {
            let _ = child.kill();
            let _ = child.wait();
        }
        Ok(())
    }

    fn reject_shell_unit(unit: &str) -> Result<(), DisplayOsError> {
        if unit == "tvos-shell.service" {
            return Err(DisplayOsError::Unsupported(
                "tvos-shell.service must use in-process DRM master handoff".into(),
            ));
        }
        Ok(())
    }
}

impl Default for LinuxDisplayOsExecutor {
    fn default() -> Self { Self::new() }
}

impl Drop for LinuxDisplayOsExecutor {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.children.lock() {
            for (_, mut child) in guard.drain() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
}

impl DisplayOsExecutor for LinuxDisplayOsExecutor {
    fn execute(&self, action: &TransitionAction) -> Result<(), DisplayOsError> {
        match action {
            TransitionAction::Flush => Self::run_cmd("Flush", &["sync".to_owned()]),
            TransitionAction::ReleaseDrmMaster => self.set_drm_master(false),
            TransitionAction::AcquireDrmMaster => self.set_drm_master(true),
            TransitionAction::DrawSplash => Self::run_cmd("DrawSplash", &build_splash_cmd()),
            TransitionAction::CecStandby => self.run_cec("CecStandby", &build_cec_standby_cmd(&self.cec_device)),
            TransitionAction::CecWake => self.run_cec("CecWake", &build_cec_wake_cmd(&self.cec_device)),
            TransitionAction::KmsDpms(on) => Self::write_sysfs_children(
                &self.sysfs_drm_root,
                "dpms",
                if *on { "On\n" } else { "Off\n" },
                &format!("KmsDpms({on})"),
            ),
            TransitionAction::SetGovernor(gov) => Self::write_sysfs_children(
                &self.sysfs_cpu_root,
                "cpufreq/scaling_governor",
                &format!("{gov}\n"),
                &format!("SetGovernor({gov})"),
            ),
            TransitionAction::P2pPause => Self::run_cmd("P2pPause", &build_p2p_cmd(&self.p2p_iface, false)),
            TransitionAction::P2pResume => Self::run_cmd("P2pResume", &build_p2p_cmd(&self.p2p_iface, true)),
            TransitionAction::StartUnit(unit) => {
                Self::reject_shell_unit(unit)?;
                if let Some(app) = parse_webapp_unit(unit) {
                    return self.start_webapp(app);
                }
                Self::run_cmd(&format!("StartUnit({unit})"), &["systemctl".into(), "start".into(), unit.clone()])
            }
            TransitionAction::StopUnit(unit) => {
                Self::reject_shell_unit(unit)?;
                if let Some(app) = parse_webapp_unit(unit) {
                    return self.stop_webapp(app);
                }
                Self::run_cmd(&format!("StopUnit({unit})"), &["systemctl".into(), "stop".into(), unit.clone()])
            }
            TransitionAction::Reboot => Self::run_cmd("Reboot", &build_power_cmd(true)),
            TransitionAction::Poweroff => Self::run_cmd("Poweroff", &build_power_cmd(false)),
        }
    }
}

#[derive(Debug, Default)]
struct RecordingInner {
    actions: Vec<TransitionAction>,
    fail_on: Option<(TransitionAction, String)>,
}

/// Deterministic in-memory `DisplayOsExecutor` fake for unit and integration tests.
#[derive(Debug, Default)]
pub struct RecordingOsExecutor {
    inner: Mutex<RecordingInner>,
}

impl RecordingOsExecutor {
    pub fn new() -> Self { Self::default() }

    pub fn fail_on(&self, action: TransitionAction, message: impl Into<String>) {
        if let Ok(mut g) = self.inner.lock() {
            g.fail_on = Some((action, message.into()));
        }
    }

    pub fn actions(&self) -> Vec<TransitionAction> {
        self.inner.lock().map(|g| g.actions.clone()).unwrap_or_default()
    }

    pub fn clear(&self) {
        if let Ok(mut g) = self.inner.lock() {
            g.actions.clear();
        }
    }
}

impl DisplayOsExecutor for RecordingOsExecutor {
    fn execute(&self, action: &TransitionAction) -> Result<(), DisplayOsError> {
        let mut g = self
            .inner
            .lock()
            .map_err(|_| action_err(format!("{action:?}"), "recording executor lock poisoned"))?;
        g.actions.push(action.clone());
        if let Some((ref target, ref msg)) = g.fail_on
            && target == action
        {
            return Err(action_err(format!("{action:?}"), msg.clone()));
        }
        Ok(())
    }
}
