//! Regression tests for KA-5 auto-review findings on `app`.
//!
//! Covers:
//! - `SimApp` keeps `router_rx` live, records OS commands via `SimOsCommandPort`,
//!   resolves known catalog items via `SimStreamResolver`, and drains/applies
//!   router commands via `drain_effect_commands()`.
//! - `load_ui_remote_pwa_html()` resolves the canonical `ui-remote-pwa` asset
//!   independent of CWD and returns `Err` when `ZEPHYR_REMOTE_PWA_DIR` points
//!   to a missing directory (no hand-written HTML fallback).

use std::fs;
use std::sync::Mutex;

use app::{build_sim_app, load_ui_remote_pwa_html, AppError, RecordedOsCommand};
use contracts::common::PlaybackGen;
use contracts::kernel::{ClientCommand, CoreEvent, PlaybackPhase};
use kernel::KernelIngressPort;
use kernel_playback::PlaybackEffect;
use kernel_ports::MediaEvent;

static ENV_CWD_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn sim_app_records_play_os_command_and_drains_router_commands() {
    let mut app = build_sim_app();
    let sub = app.kernel().subscribe();

    // Seed playback state for gen 1 so StreamReady transitions cleanly.
    app.kernel_mut()
        .submit_command(ClientCommand::Play {
            media_id: "mock-live-1".to_owned(),
            gen: PlaybackGen(1),
        })
        .expect("Play command should enqueue");
    app.kernel_mut()
        .drain_all()
        .expect("draining Play command should succeed");

    // 1. Known catalog item resolves and records an OS play command.
    app.effects_mut().execute(PlaybackEffect::ResolveAndPlay {
        media_id: "mock-live-1".to_owned(),
        gen: PlaybackGen(1),
    });
    app.effects_mut().join_all();

    let recorded = app.recorded_os_commands();
    assert!(
        recorded.iter().any(|cmd| matches!(
            cmd,
            RecordedOsCommand::Play(spec) if spec.gen == 1 && spec.url.contains("mock-live-1")
        )),
        "expected SimOsCommandPort to record Play for mock-live-1, got: {recorded:?}"
    );

    // 2. MediaEvent::Started flows through router_rx -> drain_effect_commands() -> KernelRouter.
    app.effects().pump_media_event(MediaEvent::Started { gen: 1 });
    let drained_started = app.drain_effect_commands();
    assert_eq!(drained_started, 1, "expected StreamReady command to be drained");

    let mut saw_playing = false;
    while let Some(ev) = sub.try_recv() {
        if let CoreEvent::PlaybackState { snapshot, .. } = ev {
            if snapshot.gen == PlaybackGen(1) && snapshot.phase == PlaybackPhase::Playing {
                saw_playing = true;
            }
        }
    }
    assert!(saw_playing, "expected Playing PlaybackState event after draining StreamReady");

    // 3. Unknown media ID emits StreamFailed on router_rx and is drained/applied.
    app.effects_mut().execute(PlaybackEffect::ResolveAndPlay {
        media_id: "does-not-exist".to_owned(),
        gen: PlaybackGen(2),
    });
    app.effects_mut().join_all();
    let drained_failed = app.drain_effect_commands();
    assert_eq!(
        drained_failed, 1,
        "expected StreamFailed command for unknown media ID to be drained"
    );
}

#[test]
fn load_ui_remote_pwa_html_errors_when_override_dir_is_missing_from_temp_cwd() {
    let _guard = ENV_CWD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let orig_cwd = std::env::current_dir().expect("read current_dir");
    let orig_env = std::env::var_os("ZEPHYR_REMOTE_PWA_DIR");

    let tmp_cwd = std::env::temp_dir().join(format!("zephyr_ka5_cwd_{}", std::process::id()));
    let missing_dir = std::env::temp_dir().join(format!(
        "zephyr_ka5_missing_pwa_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&tmp_cwd);
    let _ = fs::remove_dir_all(&missing_dir);
    fs::create_dir_all(&tmp_cwd).expect("create temp cwd");

    std::env::set_current_dir(&tmp_cwd).expect("chdir to temp cwd");
    std::env::set_var("ZEPHYR_REMOTE_PWA_DIR", &missing_dir);
    let missing_result = load_ui_remote_pwa_html();

    std::env::remove_var("ZEPHYR_REMOTE_PWA_DIR");
    let default_from_temp_cwd = load_ui_remote_pwa_html();

    // Restore original process state before asserting.
    std::env::set_current_dir(&orig_cwd).expect("restore current_dir");
    match orig_env {
        Some(val) => std::env::set_var("ZEPHYR_REMOTE_PWA_DIR", val),
        None => std::env::remove_var("ZEPHYR_REMOTE_PWA_DIR"),
    }
    let _ = fs::remove_dir_all(&tmp_cwd);

    match missing_result {
        Err(AppError::Backend { target, reason }) => {
            assert_eq!(target, "live");
            assert!(
                reason.contains("ZEPHYR_REMOTE_PWA_DIR"),
                "error reason should mention ZEPHYR_REMOTE_PWA_DIR, got: {reason}"
            );
        }
        other => panic!(
            "expected Err(AppError::Backend) for missing ZEPHYR_REMOTE_PWA_DIR, got: {other:?}"
        ),
    }

    let html = default_from_temp_cwd
        .expect("canonical ui-remote-pwa index.html should resolve independent of CWD");
    assert!(
        html.contains("Phone Remote") && html.contains("WebSocket"),
        "expected canonical ui-remote-pwa HTML"
    );
}
