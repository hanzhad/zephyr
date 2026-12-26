//! Acceptance tests for Phase 2 `app` (Composition Root & CLI).
//!
//! Offline only: wires all V2 layers in `--sim` mode with constructor
//! injection, `display-sim`, `provider-mock`, and in-memory stores.
//! Zero `#[ignore]` markers.

use display::CompositorMode;
use app::{build_sim_app, parse_args, AppMode, SmokeTarget};
use contracts::common::KeyCode;
use contracts::kernel::{AudioControlCmd, ClientCommand, CoreEvent};
use display::DisplayOutput;
use kernel::KernelIngressPort;
use ui_screen_tv::TvScreen;

#[test]
fn cli_parses_sim_mode() {
    assert_eq!(parse_args(&["--sim"]), Ok(AppMode::Sim));
}

#[test]
fn cli_parses_all_smoke_targets() {
    let cases = [
        ("audio-hdmi", SmokeTarget::AudioHdmi),
        ("audio-jack", SmokeTarget::AudioJack),
        ("display-hdmi", SmokeTarget::DisplayHdmi),
        ("compositor", SmokeTarget::Compositor),
        ("hal-cec", SmokeTarget::HalCec),
        ("hal-input", SmokeTarget::HalInput),
        ("hal-wifi", SmokeTarget::HalWifi),
    ];

    for (raw, expected) in cases {
        assert_eq!(
            parse_args(&["--smoke", raw]),
            Ok(AppMode::Smoke(expected)),
            "expected --smoke {raw} to parse as {expected:?}"
        );
    }
}

#[test]
fn cli_rejects_invalid_and_incomplete_flags() {
    assert!(parse_args(&["--unknown"]).is_err());
    assert!(parse_args(&["--smoke"]).is_err());
    assert!(parse_args(&["--smoke", "nonexistent-target"]).is_err());
    assert!(parse_args(&["--sim", "--smoke", "hal-cec"]).is_err());
}

#[test]
fn sim_app_wires_layers_and_handles_volume_and_back_commands() {
    let mut app = build_sim_app();
    let sub = app.kernel().subscribe();

    app.kernel_mut()
        .submit_command(ClientCommand::AudioControl(AudioControlCmd::SetVolume {
            level_pct: 55,
        }))
        .expect("SetVolume command should enqueue");
    app.kernel_mut()
        .submit_command(ClientCommand::HardwareKey(KeyCode::Back))
        .expect("Back key command should enqueue");

    app.kernel_mut()
        .drain_all()
        .expect("draining queued commands should succeed");

    match sub.try_recv().expect("AudioState event should be emitted") {
        CoreEvent::AudioState {
            state_rev,
            snapshot,
        } => {
            assert_eq!(state_rev, 1);
            assert_eq!(snapshot.volume_pct, 55);
            assert!(!snapshot.muted);
        }
        other => panic!("expected AudioState event, got {other:?}"),
    }

    match sub.try_recv().expect("HardwareKey event should be emitted") {
        CoreEvent::HardwareKey(KeyCode::Back) => {}
        other => panic!("expected HardwareKey(Back) event, got {other:?}"),
    }

    assert!(sub.try_recv().is_none());
}

#[test]
fn sim_app_renders_non_blank_ui_frame_through_sim_display() {
    let app = build_sim_app();
    let frame = app.screens().build_frame(TvScreen::Home, 1);
    assert!(!frame.ops.is_empty(), "home frame should contain draw ops");

    let display = app.display();
    display
        .render_frame(&frame)
        .expect("SimDisplayOutput::render_frame should succeed");

    let pixels = display.pixels();
    assert!(
        pixels.iter().any(|&channel| channel != 0),
        "rendered framebuffer must not be blank"
    );

    display
        .present_frame(frame.surface_epoch, CompositorMode::UiOnly, &[], None)
        .expect("SimDisplayOutput::present_frame should succeed");
    assert_eq!(display.presented_frames(), 1);
}

#[test]
fn sim_app_shutdown_is_clean_and_idempotent() {
    let mut app = build_sim_app();
    app.shutdown();
    assert!(app.kernel().is_shutdown());

    // Second shutdown must be a safe no-op.
    app.shutdown();
    assert!(app.kernel().is_shutdown());

    assert!(
        app.kernel_mut()
            .submit_command(ClientCommand::HardwareKey(KeyCode::Back))
            .is_err(),
        "commands submitted after shutdown must be rejected"
    );
}
