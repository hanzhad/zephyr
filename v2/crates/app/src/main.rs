use std::process::ExitCode;

use app::{build_sim_app, parse_args, AppMode};
use display::DisplayOutput;
use ui_screen_tv::TvScreen;

fn main() -> ExitCode {
    let owned: Vec<String> = std::env::args().skip(1).collect();
    let refs: Vec<&str> = owned.iter().map(String::as_str).collect();

    let mode = match parse_args(&refs) {
        Ok(mode) => mode,
        Err(err) => {
            eprintln!("error: {err}");
            eprintln!(
                "usage: app --sim | --smoke <audio-hdmi|audio-jack|display-hdmi|compositor|hal-cec|hal-input|hal-wifi>"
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
            if let Err(err) = sim.display().present_frame(frame.surface_epoch, &[], None) {
                eprintln!("sim present failed: {err:?}");
                return ExitCode::FAILURE;
            }
            sim.shutdown();
            ExitCode::SUCCESS
        }
        AppMode::Smoke(target) => {
            println!("smoke target selected: {}", target.as_str());
            ExitCode::SUCCESS
        }
    }
}
