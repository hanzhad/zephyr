//! Acceptance tests for `KA-6` real `--smoke` hardware probe CLI gates.
//!
//! Covers `--smoke all`, all 7 named probes via an injectable `SmokeProbes`
//! trait, and rejection of unknown probe names without requiring Pi hardware.

use std::process::Command;
use std::sync::Mutex;

use app::{
    parse_args, run_smoke_all_with_probes, run_smoke_cli_with_probes, run_smoke_with_probes,
    AppMode, SmokeProbes, SmokeSummary, SmokeTarget,
};

const ALL_PROBE_CASES: [(&str, SmokeTarget); 7] = [
    ("mpv-compositor", SmokeTarget::Compositor),
    ("display-hdmi", SmokeTarget::DisplayHdmi),
    ("audio-hdmi", SmokeTarget::AudioHdmi),
    ("audio-jack", SmokeTarget::AudioJack),
    ("hal-cec", SmokeTarget::HalCec),
    ("hal-input", SmokeTarget::HalInput),
    ("hal-wifi", SmokeTarget::HalWifi),
];

struct RecordingSmokeProbes {
    calls: Mutex<Vec<&'static str>>,
    fail_target: Option<&'static str>,
}

impl RecordingSmokeProbes {
    fn all_pass() -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            fail_target: None,
        }
    }

    fn failing(name: &'static str) -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            fail_target: Some(name),
        }
    }

    fn calls(&self) -> Vec<&'static str> {
        self.calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn record(&self, name: &'static str) -> Result<String, String> {
        self.calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(name);
        if self.fail_target == Some(name) {
            Err(format!("injected-fail-{name}"))
        } else {
            Ok(format!("ok-{name}"))
        }
    }
}

impl SmokeProbes for RecordingSmokeProbes {
    fn mpv_compositor(&self) -> Result<String, String> {
        self.record("mpv-compositor")
    }

    fn display_hdmi(&self) -> Result<String, String> {
        self.record("display-hdmi")
    }

    fn audio_hdmi(&self) -> Result<String, String> {
        self.record("audio-hdmi")
    }

    fn audio_jack(&self) -> Result<String, String> {
        self.record("audio-jack")
    }

    fn hal_cec(&self) -> Result<String, String> {
        self.record("hal-cec")
    }

    fn hal_input(&self) -> Result<String, String> {
        self.record("hal-input")
    }

    fn hal_wifi(&self) -> Result<String, String> {
        self.record("hal-wifi")
    }
}

#[test]
fn parse_args_accepts_smoke_all() {
    assert_eq!(parse_args(&["--smoke", "all"]), Ok(AppMode::SmokeAll));
}

#[test]
fn parse_args_accepts_mpv_compositor_and_all_seven_probe_names() {
    for (name, expected_target) in ALL_PROBE_CASES {
        assert_eq!(
            parse_args(&["--smoke", name]),
            Ok(AppMode::Smoke(expected_target)),
            "expected --smoke {name} to parse as AppMode::Smoke({expected_target:?})"
        );
    }
}

#[test]
fn smoke_all_runs_all_seven_probes_and_passes_when_all_succeed() {
    let probes = RecordingSmokeProbes::all_pass();
    let summary: SmokeSummary = run_smoke_all_with_probes(&probes);

    assert_eq!(summary.outcomes.len(), 7);
    assert!(summary.all_passed());
    assert_eq!(summary.exit_code(), 0);

    let recorded = probes.calls();
    assert_eq!(recorded.len(), 7, "all 7 probes must run exactly once");
    for (name, _) in ALL_PROBE_CASES {
        assert_eq!(
            recorded.iter().filter(|&&c| c == name).count(),
            1,
            "probe {name} must be called once"
        );
    }

    let text = summary.format_summary();
    for (name, _) in ALL_PROBE_CASES {
        assert!(
            text.contains(name),
            "summary must include probe name {name}: {text}"
        );
        assert!(
            text.contains(&format!("ok-{name}")),
            "summary must include ok detail for {name}: {text}"
        );
    }

    let cli_probes = RecordingSmokeProbes::all_pass();
    let cli_summary = run_smoke_cli_with_probes(&["--smoke", "all"], &cli_probes)
        .expect("--smoke all must succeed via CLI dispatch");
    assert!(cli_summary.all_passed());
    assert_eq!(cli_summary.exit_code(), 0);
    assert_eq!(cli_probes.calls().len(), 7);
}

#[test]
fn smoke_all_fails_with_per_probe_details_when_any_single_probe_fails() {
    for (failing_name, failing_target) in ALL_PROBE_CASES {
        let probes = RecordingSmokeProbes::failing(failing_name);
        let summary = run_smoke_all_with_probes(&probes);

        assert_eq!(
            probes.calls().len(),
            7,
            "all 7 probes must still run when {failing_name} fails"
        );
        assert_eq!(summary.outcomes.len(), 7);
        assert!(
            !summary.all_passed(),
            "all_passed() must be false when {failing_name} fails"
        );
        assert_ne!(
            summary.exit_code(),
            0,
            "exit_code() must be non-zero when {failing_name} fails"
        );

        let failed_count = summary.outcomes.iter().filter(|o| o.result.is_err()).count();
        assert_eq!(
            failed_count, 1,
            "exactly one probe outcome should fail for {failing_name}"
        );

        let failed = summary
            .outcomes
            .iter()
            .find(|o| o.target == failing_target)
            .expect("failing target outcome must be present");
        assert_eq!(failed.name, failing_name);
        let expected_reason = format!("injected-fail-{failing_name}");
        assert!(
            failed
                .result
                .as_ref()
                .expect_err("target must be Err")
                .contains(&expected_reason),
            "failing outcome must retain error detail"
        );

        let text = summary.format_summary();
        assert!(
            text.contains(failing_name) && text.contains(&expected_reason),
            "summary must include failing probe {failing_name} and reason: {text}"
        );
    }
}

#[test]
fn smoke_single_probe_runs_only_the_named_probe() {
    for (name, target) in ALL_PROBE_CASES {
        let pass_probes = RecordingSmokeProbes::all_pass();
        let summary = run_smoke_cli_with_probes(&["--smoke", name], &pass_probes)
            .expect("known smoke probe must dispatch");

        assert_eq!(
            pass_probes.calls(),
            vec![name],
            "--smoke {name} must invoke only {name}"
        );
        assert_eq!(summary.outcomes.len(), 1);
        assert_eq!(summary.outcomes[0].name, name);
        assert_eq!(summary.outcomes[0].target, target);
        assert!(summary.all_passed());
        assert_eq!(summary.exit_code(), 0);

        let fail_probes = RecordingSmokeProbes::failing(name);
        let fail_summary = run_smoke_with_probes(target, &fail_probes);
        assert_eq!(fail_probes.calls(), vec![name]);
        assert!(!fail_summary.all_passed());
        assert_ne!(fail_summary.exit_code(), 0);
        assert!(
            fail_summary
                .format_summary()
                .contains(&format!("injected-fail-{name}")),
            "single-probe failure summary must include error detail"
        );
    }
}

#[test]
fn smoke_cli_rejects_unknown_probe_name() {
    let probes = RecordingSmokeProbes::all_pass();
    assert!(parse_args(&["--smoke", "unknown-probe"]).is_err());

    let err = run_smoke_cli_with_probes(&["--smoke", "unknown-probe"], &probes)
        .expect_err("unknown smoke probe must return Err");
    assert!(
        err.contains("unknown-probe"),
        "error message should mention the invalid probe name: {err}"
    );
    assert!(
        probes.calls().is_empty(),
        "unknown probe name must not run any probe"
    );
}

#[test]
fn smoke_binary_exits_nonzero_for_unknown_probe() {
    let output = Command::new(env!("CARGO_BIN_EXE_app"))
        .args(["--smoke", "nonexistent-probe"])
        .output()
        .expect("app binary should execute");

    assert!(
        !output.status.success(),
        "unknown --smoke probe must exit non-zero"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.trim().is_empty(),
        "unknown --smoke probe must emit an error message on stderr"
    );
}
