//! Acceptance tests for Phase 2B Step 3 `app` live mode and real smoke dispatch.
//!
//! Offline only: tests `AppMode::Live`, CLI parsing, and `run_smoke` behavior
//! on a host without Raspberry Pi hardware devices (`/dev/dri/card0`,
//! `/dev/cec0`, `/dev/input/event0`). Zero `#[ignore]` markers.

use std::path::PathBuf;

use app::{build_sim_app, parse_args, run_smoke, AppError, AppMode, SmokeReport, SmokeTarget};

const ALL_SMOKE_TARGETS: [SmokeTarget; 7] = [
    SmokeTarget::AudioHdmi,
    SmokeTarget::AudioJack,
    SmokeTarget::DisplayHdmi,
    SmokeTarget::Compositor,
    SmokeTarget::HalCec,
    SmokeTarget::HalInput,
    SmokeTarget::HalWifi,
];

#[test]
fn app_mode_live_variant_constructs_and_preserves_sim() {
    let live = AppMode::Live {
        bind_addr: "127.0.0.1:8080".to_owned(),
        data_dir: PathBuf::from("/tmp/zephyr-data"),
    };

    match &live {
        AppMode::Live {
            bind_addr,
            data_dir,
        } => {
            assert_eq!(bind_addr, "127.0.0.1:8080");
            assert_eq!(data_dir, &PathBuf::from("/tmp/zephyr-data"));
        }
        other => panic!("expected AppMode::Live, got {other:?}"),
    }

    assert_ne!(live, AppMode::Sim);
    assert_eq!(parse_args(&["--sim"]), Ok(AppMode::Sim));
}

#[test]
fn cli_parses_live_mode_and_rejects_incomplete_live_flags() {
    let parsed = parse_args(&["--live", "127.0.0.1:8080", "/tmp/zephyr-data"]);
    assert_eq!(
        parsed,
        Ok(AppMode::Live {
            bind_addr: "127.0.0.1:8080".to_owned(),
            data_dir: PathBuf::from("/tmp/zephyr-data"),
        })
    );

    assert!(parse_args(&["--live"]).is_err());
    assert!(parse_args(&["--live", "127.0.0.1:8080"]).is_err());
    assert!(parse_args(&["--sim", "--live", "127.0.0.1:8080", "/tmp/zephyr-data"]).is_err());
}

#[test]
fn run_smoke_accepts_all_targets_and_returns_structured_result() {
    for target in ALL_SMOKE_TARGETS {
        let first: Result<SmokeReport, AppError> = run_smoke(target);
        let second: Result<SmokeReport, AppError> = run_smoke(target);

        assert_eq!(
            first.is_ok(),
            second.is_ok(),
            "run_smoke({target:?}) must return deterministic Ok/Err status"
        );

        match first {
            Ok(report) => {
                assert!(
                    !format!("{report:?}").is_empty(),
                    "SmokeReport for {target:?} must have non-empty Debug output"
                );
            }
            Err(err) => {
                assert!(
                    !format!("{err:?}").is_empty(),
                    "AppError for {target:?} must have non-empty Debug output"
                );
            }
        }
    }
}

#[test]
fn run_smoke_hardware_targets_handle_missing_devices_without_panicking() {
    for target in [
        SmokeTarget::DisplayHdmi,
        SmokeTarget::HalCec,
        SmokeTarget::HalInput,
    ] {
        let result: Result<SmokeReport, AppError> = run_smoke(target);
        match result {
            Ok(report) => {
                assert_eq!(report.target, target);
                assert!(
                    !report.detail.trim().is_empty(),
                    "SmokeReport for {target:?} must include non-empty detail"
                );
            }
            Err(AppError::Unavailable {
                target: err_target,
                reason,
            }) => {
                assert_eq!(err_target, target.as_str());
                assert!(
                    !reason.trim().is_empty(),
                    "unavailable error for {target:?} must include a non-empty reason"
                );
            }
            Err(other) => {
                panic!("expected Ok or AppError::Unavailable for {target:?}, got {other:?}");
            }
        }
    }

    if std::env::var_os("ZEPHYR_CEC_DEVICE").is_none() {
        assert!(
            matches!(
                run_smoke(SmokeTarget::HalCec),
                Err(AppError::Unavailable {
                    target: "hal-cec",
                    ..
                })
            ),
            "HalCec must return Unavailable when ZEPHYR_CEC_DEVICE is unset"
        );
    }
}

#[test]
fn build_sim_app_remains_functional_with_live_mode_added() {
    let mut sim = build_sim_app();
    assert!(!sim.kernel().is_shutdown());
    sim.shutdown();
    assert!(sim.kernel().is_shutdown());
}
