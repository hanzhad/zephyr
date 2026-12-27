use std::process::ExitCode;

use app::{
    build_sim_app, parse_args, run_smoke_all_with_probes, run_smoke_with_probes, AppMode,
    LiveRuntime, RealSmokeProbes,
};
use display::{CompositorMode, DisplayOutput};
use hal_drm_egl::LinuxFbScanout;
use ui_screen_tv::TvScreen;

fn main() -> ExitCode {
    let owned: Vec<String> = std::env::args().skip(1).collect();
    let refs: Vec<&str> = owned.iter().map(String::as_str).collect();

    let mode = match parse_args(&refs) {
        Ok(mode) => mode,
        Err(err) => {
            eprintln!("error: {err}");
            eprintln!(
                "usage: app --sim | --live <bind_addr> <data_dir> | --smoke <all|mpv-compositor|compositor|display-hdmi|audio-hdmi|audio-jack|hal-cec|hal-input|hal-wifi>"
            );
            return ExitCode::from(2);
        }
    };

    match mode {
        AppMode::Sim => {
            let mut sim = build_sim_app();
            let frame = sim.screens().build_frame(TvScreen::Home, 1);
            if let Err(err) = sim.display().render_frame(&frame) {
                eprintln!("sim render failed: {err:?}");
                return ExitCode::FAILURE;
            }
            if let Err(err) = sim.display().present_frame(frame.surface_epoch, CompositorMode::UiOnly, &[], None) {
                eprintln!("sim present failed: {err:?}");
                return ExitCode::FAILURE;
            }
            sim.shutdown();
            ExitCode::SUCCESS
        }
        AppMode::Live {
            bind_addr,
            data_dir,
        } => match LiveRuntime::start(&bind_addr, &data_dir, LinuxFbScanout::default_linux().ok()) {
            Ok(runtime) => {
                let addr = runtime
                    .local_addr()
                    .map(|a| a.to_string())
                    .unwrap_or_else(|_| bind_addr.clone());
                println!(
                    "live server listening on {addr} (data_dir={}, {})",
                    data_dir.display(),
                    runtime.fb_summary()
                );
                loop {
                    std::thread::sleep(std::time::Duration::from_millis(250));
                }
            }
            Err(err) => {
                eprintln!("live startup failed: {err}");
                ExitCode::FAILURE
            }
        },
        AppMode::SmokeAll => {
            let summary = run_smoke_all_with_probes(&RealSmokeProbes);
            if summary.all_passed() {
                println!("{}", summary.format_summary());
            } else {
                eprintln!("{}", summary.format_summary());
            }
            ExitCode::from(summary.exit_code())
        }
        AppMode::Smoke(target) => {
            let summary = run_smoke_with_probes(target, &RealSmokeProbes);
            if summary.all_passed() {
                println!("{}", summary.format_summary());
            } else {
                eprintln!("{}", summary.format_summary());
            }
            ExitCode::from(summary.exit_code())
        }
    }
}
