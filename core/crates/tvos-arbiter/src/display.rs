use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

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
    StopUnit(String),
    DrawSplash,
    CecStandby,
    CecWake,
    KmsDpms(bool),
    SetGovernor(String),
    P2pPause,
    P2pResume,
    StartUnit(String),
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

fn display_unit(state: DisplayState, app: Option<WebAppName>) -> Option<String> {
    match state {
        DisplayState::Shell => Some("tvos-shell.service".to_owned()),
        DisplayState::WebApp => app.map(|a| format!("web-app@{}.service", web_app_slug(a))),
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
        let current_unit = display_unit(guard.state, guard.app);

        if target == DisplayState::Standby {
            actions.push(TransitionAction::Flush);
            if let Some(unit) = current_unit {
                actions.push(TransitionAction::StopUnit(unit));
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
            if let Some(unit) = current_unit {
                actions.push(TransitionAction::StopUnit(unit));
            }
            actions.push(TransitionAction::DrawSplash);
        }

        match target {
            DisplayState::Shell => {
                actions.push(TransitionAction::StartUnit("tvos-shell.service".to_owned()));
                if is_p2p_allowed(DisplayState::Shell, playing, hotspot) {
                    actions.push(TransitionAction::P2pResume);
                }
            }
            DisplayState::WebApp => {
                if let Some(unit) = display_unit(DisplayState::WebApp, valid_app) {
                    actions.push(TransitionAction::StartUnit(unit));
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
