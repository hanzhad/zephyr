use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use tvos_arbiter::display::{
    DisplayOsError, DisplayOsExecutor, LinuxDisplayOsExecutor, RecordingOsExecutor,
    TransitionApplyError, build_p2p_cmd, build_power_cmd, build_splash_cmd,
    build_webapp_launch_cmd, parse_webapp_unit,
};
use tvos_arbiter::{ArbitratorError, DisplayState, DisplayStateMachine, TransitionAction};
use tvos_protocol::WebAppName;

fn unique_temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "zephyr-display-exec-{label}-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn drm_master_handoff_never_stops_or_starts_tvos_shell_unit() {
    let sm = DisplayStateMachine::new();
    let targets = [
        (DisplayState::AirPlay, None),
        (DisplayState::Miracast, None),
        (DisplayState::WebApp, Some(WebAppName::Netflix)),
        (DisplayState::Standby, None),
    ];

    for (target, app) in targets {
        let leave_plan = sm
            .plan_transition(target, Some("holder"), Some("Phone"), app, None, None)
            .unwrap();
        assert!(
            leave_plan
                .actions
                .contains(&TransitionAction::ReleaseDrmMaster),
            "leaving Shell to {target:?} must emit ReleaseDrmMaster"
        );
        assert!(
            !leave_plan.actions.iter().any(|a| matches!(
                a,
                TransitionAction::StopUnit(u) | TransitionAction::StartUnit(u)
                    if u == "tvos-shell.service"
            )),
            "transition to {target:?} must never stop/start tvos-shell.service"
        );
    }
}

#[test]
fn apply_transition_executes_actions_in_order_via_recording_executor() {
    let mut sm = DisplayStateMachine::new();
    let exec = RecordingOsExecutor::new();

    // Shell -> AirPlay
    let plan = sm
        .apply_transition(
            DisplayState::AirPlay,
            Some("airplay"),
            Some("iPhone"),
            None,
            &exec,
        )
        .unwrap();
    assert_eq!(sm.display_state(), DisplayState::AirPlay);
    assert_eq!(
        plan.actions,
        vec![
            TransitionAction::ReleaseDrmMaster,
            TransitionAction::DrawSplash,
            TransitionAction::P2pPause,
        ]
    );
    assert_eq!(exec.actions(), plan.actions);
    exec.clear();

    // AirPlay -> Shell
    let back = sm
        .apply_transition(DisplayState::Shell, None, None, None, &exec)
        .unwrap();
    assert_eq!(sm.display_state(), DisplayState::Shell);
    assert_eq!(
        back.actions,
        vec![
            TransitionAction::DrawSplash,
            TransitionAction::AcquireDrmMaster,
            TransitionAction::P2pResume,
        ]
    );
    assert_eq!(exec.actions(), back.actions);
    exec.clear();

    // Shell -> WebApp(Netflix)
    let web = sm
        .apply_transition(
            DisplayState::WebApp,
            Some("panel"),
            None,
            Some(WebAppName::Netflix),
            &exec,
        )
        .unwrap();
    assert_eq!(sm.display_state(), DisplayState::WebApp);
    assert_eq!(
        web.actions,
        vec![
            TransitionAction::ReleaseDrmMaster,
            TransitionAction::DrawSplash,
            TransitionAction::StartUnit("web-app@netflix.service".into()),
            TransitionAction::P2pPause,
        ]
    );
    assert_eq!(exec.actions(), web.actions);
    exec.clear();

    // WebApp(Netflix) -> Standby
    let sb = sm
        .apply_transition(DisplayState::Standby, Some("power"), None, None, &exec)
        .unwrap();
    assert_eq!(sm.display_state(), DisplayState::Standby);
    assert_eq!(
        sb.actions,
        vec![
            TransitionAction::Flush,
            TransitionAction::StopUnit("web-app@netflix.service".into()),
            TransitionAction::CecStandby,
            TransitionAction::KmsDpms(false),
            TransitionAction::SetGovernor("powersave".into()),
            TransitionAction::P2pPause,
        ]
    );
    assert_eq!(exec.actions(), sb.actions);
    exec.clear();

    // Standby -> Shell
    let wake = sm
        .apply_transition(DisplayState::Shell, None, None, None, &exec)
        .unwrap();
    assert_eq!(sm.display_state(), DisplayState::Shell);
    assert_eq!(
        wake.actions,
        vec![
            TransitionAction::SetGovernor("ondemand".into()),
            TransitionAction::KmsDpms(true),
            TransitionAction::CecWake,
            TransitionAction::AcquireDrmMaster,
            TransitionAction::P2pResume,
        ]
    );
    assert_eq!(exec.actions(), wake.actions);
}

#[test]
fn apply_transition_reports_structured_error_and_preserves_state_on_failure() {
    let mut sm = DisplayStateMachine::new();
    let exec = RecordingOsExecutor::new();
    exec.fail_on(TransitionAction::KmsDpms(false), "dpms sysfs io error");

    let err = sm
        .apply_transition(DisplayState::Standby, Some("power"), None, None, &exec)
        .unwrap_err();

    match err {
        TransitionApplyError::Execution {
            step,
            action,
            source,
        } => {
            assert_eq!(step, 3);
            assert!(action.contains("KmsDpms"));
            assert_eq!(
                source,
                DisplayOsError::ActionFailed {
                    action: "KmsDpms(false)".into(),
                    message: "dpms sysfs io error".into(),
                }
            );
        }
        other => panic!("expected Execution error, got {other:?}"),
    }

    // State machine remains in Shell because execution failed before commit.
    assert_eq!(sm.display_state(), DisplayState::Shell);
    assert_eq!(
        exec.actions(),
        vec![
            TransitionAction::Flush,
            TransitionAction::ReleaseDrmMaster,
            TransitionAction::CecStandby,
            TransitionAction::KmsDpms(false),
        ]
    );

    // Planning error propagates as TransitionApplyError::Arbitrator.
    let plan_err = sm
        .apply_transition(DisplayState::WebApp, Some("panel"), None, None, &exec)
        .unwrap_err();
    assert!(matches!(
        plan_err,
        TransitionApplyError::Arbitrator(ArbitratorError::InvalidTransition(_))
    ));
}

#[test]
fn linux_executor_sysfs_dpms_governor_and_drm_hook() {
    let root = unique_temp_dir("sysfs");
    let drm_root = root.join("drm");
    let hdmi_dir = drm_root.join("card0-HDMI-A-1");
    fs::create_dir_all(&hdmi_dir).unwrap();
    let dpms_file = hdmi_dir.join("dpms");
    fs::write(&dpms_file, "On\n").unwrap();

    let cpu_root = root.join("cpu");
    let cpu0_gov = cpu_root.join("cpu0/cpufreq/scaling_governor");
    let cpu1_gov = cpu_root.join("cpu1/cpufreq/scaling_governor");
    fs::create_dir_all(cpu0_gov.parent().unwrap()).unwrap();
    fs::create_dir_all(cpu1_gov.parent().unwrap()).unwrap();
    fs::write(&cpu0_gov, "ondemand\n").unwrap();
    fs::write(&cpu1_gov, "ondemand\n").unwrap();

    let drm_events: Arc<Mutex<Vec<bool>>> = Arc::new(Mutex::new(Vec::new()));
    let drm_events_cb = Arc::clone(&drm_events);

    let executor = LinuxDisplayOsExecutor::new()
        .with_sysfs_drm_root(&drm_root)
        .with_sysfs_cpu_root(&cpu_root)
        .with_drm_master_hook(move |acquire| {
            drm_events_cb.lock().unwrap().push(acquire);
            Ok(())
        });

    executor.execute(&TransitionAction::ReleaseDrmMaster).unwrap();
    executor.execute(&TransitionAction::AcquireDrmMaster).unwrap();
    assert_eq!(*drm_events.lock().unwrap(), vec![false, true]);

    executor.execute(&TransitionAction::KmsDpms(false)).unwrap();
    assert_eq!(fs::read_to_string(&dpms_file).unwrap(), "Off\n");
    executor.execute(&TransitionAction::KmsDpms(true)).unwrap();
    assert_eq!(fs::read_to_string(&dpms_file).unwrap(), "On\n");

    executor
        .execute(&TransitionAction::SetGovernor("powersave".into()))
        .unwrap();
    assert_eq!(fs::read_to_string(&cpu0_gov).unwrap(), "powersave\n");
    assert_eq!(fs::read_to_string(&cpu1_gov).unwrap(), "powersave\n");

    executor
        .execute(&TransitionAction::SetGovernor("ondemand".into()))
        .unwrap();
    assert_eq!(fs::read_to_string(&cpu0_gov).unwrap(), "ondemand\n");
    assert_eq!(fs::read_to_string(&cpu1_gov).unwrap(), "ondemand\n");

    // Guard: tvos-shell.service must never be stopped/started via unit control.
    assert!(matches!(
        executor.execute(&TransitionAction::StopUnit("tvos-shell.service".into())),
        Err(DisplayOsError::Unsupported(_))
    ));
    assert!(matches!(
        executor.execute(&TransitionAction::StartUnit("tvos-shell.service".into())),
        Err(DisplayOsError::Unsupported(_))
    ));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn linux_executor_command_builders_and_webapp_parsing() {
    assert_eq!(parse_webapp_unit("web-app@netflix.service"), Some("netflix"));
    assert_eq!(parse_webapp_unit("web-app@disney.service"), Some("disney"));
    assert_eq!(parse_webapp_unit("web-app@prime.service"), Some("prime"));
    assert_eq!(parse_webapp_unit("web-app@max.service"), Some("max"));
    assert_eq!(parse_webapp_unit("web-app@.service"), None);
    assert_eq!(parse_webapp_unit("tvos-shell.service"), None);

    let launch = build_webapp_launch_cmd("https://example.tv/app");
    assert_eq!(launch[0], "cage");
    assert_eq!(launch[1], "--");
    assert_eq!(launch[2], "chromium");
    assert!(launch.contains(&"--kiosk".to_owned()));
    assert!(launch.contains(&"https://example.tv/app".to_owned()));

    assert_eq!(
        build_p2p_cmd("p2p-dev-wlan0", false),
        vec!["wpa_cli", "-i", "p2p-dev-wlan0", "p2p_stop_find"]
    );
    assert_eq!(
        build_p2p_cmd("p2p-dev-wlan0", true),
        vec!["wpa_cli", "-i", "p2p-dev-wlan0", "p2p_listen"]
    );

    assert_eq!(build_power_cmd(true), vec!["systemctl", "reboot"]);
    assert_eq!(build_power_cmd(false), vec!["systemctl", "poweroff"]);
    assert!(!build_splash_cmd().is_empty());
}

#[test]
fn linux_executor_spawns_and_terminates_webapp_child_process() {
    let executor = LinuxDisplayOsExecutor::new()
        .with_webapp_launcher(|_slug| vec!["tail".into(), "-f".into(), "/dev/null".into()]);

    assert!(!executor.has_running_webapp("netflix"));
    executor
        .execute(&TransitionAction::StartUnit(
            "web-app@netflix.service".into(),
        ))
        .unwrap();
    assert!(executor.has_running_webapp("netflix"));

    executor
        .execute(&TransitionAction::StopUnit(
            "web-app@netflix.service".into(),
        ))
        .unwrap();
    assert!(!executor.has_running_webapp("netflix"));
}

#[test]
fn recording_executor_handles_reboot_and_poweroff_actions() {
    let exec = RecordingOsExecutor::new();
    exec.execute(&TransitionAction::Reboot).unwrap();
    exec.execute(&TransitionAction::Poweroff).unwrap();
    assert_eq!(
        exec.actions(),
        vec![TransitionAction::Reboot, TransitionAction::Poweroff]
    );
}

#[test]
fn linux_executor_drm_master_requires_persistent_fd_or_hook() {
    let executor = LinuxDisplayOsExecutor::new();

    let release_err = executor
        .execute(&TransitionAction::ReleaseDrmMaster)
        .unwrap_err();
    assert!(
        matches!(
            release_err,
            DisplayOsError::ActionFailed { ref action, .. } if action == "ReleaseDrmMaster"
        ),
        "expected ActionFailed for ReleaseDrmMaster without persistent fd/hook, got {release_err:?}"
    );

    let acquire_err = executor
        .execute(&TransitionAction::AcquireDrmMaster)
        .unwrap_err();
    assert!(
        matches!(
            acquire_err,
            DisplayOsError::ActionFailed { ref action, .. } if action == "AcquireDrmMaster"
        ),
        "expected ActionFailed for AcquireDrmMaster without persistent fd/hook, got {acquire_err:?}"
    );

    // Even when drm_device points to an existing path, never open a transient fd.
    let with_device_only = LinuxDisplayOsExecutor::new().with_drm_device("/dev/null");
    assert!(matches!(
        with_device_only.execute(&TransitionAction::ReleaseDrmMaster),
        Err(DisplayOsError::ActionFailed { .. })
    ));
}

#[test]
fn linux_executor_stop_webapp_is_idempotent_after_child_exits() {
    let executor = LinuxDisplayOsExecutor::new()
        .with_webapp_launcher(|_slug| vec!["true".into()]);

    executor
        .execute(&TransitionAction::StartUnit(
            "web-app@netflix.service".into(),
        ))
        .unwrap();

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let mut exited = false;
    while std::time::Instant::now() < deadline {
        if !executor.has_running_webapp("netflix") {
            exited = true;
            break;
        }
        std::thread::yield_now();
    }
    assert!(exited, "short-lived webapp child should exit and be pruned");

    executor
        .execute(&TransitionAction::StopUnit(
            "web-app@netflix.service".into(),
        ))
        .unwrap();
}

