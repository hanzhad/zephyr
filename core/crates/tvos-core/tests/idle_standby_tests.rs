use clap::Parser;
use tvos_core::cli::{Cli, DEFAULT_IDLE_STANDBY_SECS};
use tvos_core::{CoreConfig, CoreRuntime};
use tvos_protocol::{
    CastControlAction, CastOwner, CecPowerState, ClientCommand, CoreEvent,
    NavigationKey, PlaybackMode, PlayerSnapshot,
};
use tvos_server::CoreBackend;

fn cast_owner(rt: &CoreRuntime) -> CastOwner {
    rt.initial_connect_events()
        .into_iter()
        .find_map(|ev| match ev {
            CoreEvent::CastState { cast } => Some(cast.owner),
            _ => None,
        })
        .expect("initial_connect_events must include CastState")
}

fn player_state(rt: &CoreRuntime) -> PlayerSnapshot {
    rt.initial_connect_events()
        .into_iter()
        .find_map(|ev| match ev {
            CoreEvent::Welcome { player, .. } => Some(player),
            _ => None,
        })
        .expect("initial_connect_events must include Welcome with player snapshot")
}

#[test]
fn cli_idle_standby_defaults_to_30_minutes_and_accepts_overrides() {
    assert_eq!(DEFAULT_IDLE_STANDBY_SECS, 1800);

    let default_cli = Cli::parse_from(["tvos-core"]);
    assert_eq!(default_cli.idle_standby_secs, 1800);

    let disabled_cli = Cli::parse_from(["tvos-core", "--idle-standby-secs", "0"]);
    assert_eq!(disabled_cli.idle_standby_secs, 0);

    let custom_cli = Cli::parse_from(["tvos-core", "--idle-standby-secs", "900"]);
    assert_eq!(custom_cli.idle_standby_secs, 900);
}

#[tokio::test]
async fn idle_standby_triggers_after_timeout_and_auto_wakes_on_input() {
    let runtime = CoreRuntime::new(CoreConfig {
        idle_standby_secs: 1800,
        ..CoreConfig::default()
    })
    .await
    .expect("create runtime");

    let base = runtime.last_activity_ms();
    assert!(!runtime.check_idle_standby(base + 1_799_999));
    assert_eq!(cast_owner(&runtime), CastOwner::Shell);

    assert!(runtime.check_idle_standby(base + 1_800_000));
    assert_eq!(cast_owner(&runtime), CastOwner::Standby);
    assert_eq!(runtime.system_state().cec_state, CecPowerState::Standby);

    // Second check while already in Standby is a no-op
    assert!(!runtime.check_idle_standby(base + 3_600_000));

    // Any user key press in Standby automatically wakes the stick and TV
    let _ = runtime
        .handle_command(ClientCommand::KeyInput {
            key: NavigationKey::Ok,
            repeat: false,
        })
        .await;
    assert_eq!(cast_owner(&runtime), CastOwner::Shell);
    assert_eq!(runtime.system_state().cec_state, CecPowerState::On);

    runtime.shutdown().await;
}

#[tokio::test]
async fn idle_standby_blocked_during_active_playback_and_triggers_after_pause() {
    let runtime = CoreRuntime::new(CoreConfig {
        idle_standby_secs: 1800,
        ..CoreConfig::default()
    })
    .await
    .expect("create runtime");

    let _ = runtime
        .handle_command(ClientCommand::PlayChannel {
            tx_id: 1,
            channel_id: "ch_stb".to_owned(),
            start_timestamp_ms: None,
        })
        .await;
    assert_ne!(player_state(&runtime).mode, PlaybackMode::Idle);
    assert!(!player_state(&runtime).paused);

    // Active unpaused playback must never trigger standby and must refresh activity timestamp
    let t_playing = runtime.last_activity_ms() + 2_500_000;
    assert!(!runtime.check_idle_standby(t_playing));
    assert_eq!(cast_owner(&runtime), CastOwner::Shell);
    assert!(runtime.last_activity_ms() >= t_playing);

    // Pausing playback starts the 30-minute countdown from the pause moment
    let _ = runtime
        .handle_command(ClientCommand::SetPaused {
            tx_id: 2,
            paused: true,
        })
        .await;
    assert!(player_state(&runtime).paused);

    let paused_at = runtime.last_activity_ms();
    assert!(!runtime.check_idle_standby(paused_at + 1_799_999));
    assert!(runtime.check_idle_standby(paused_at + 1_800_000));
    assert_eq!(cast_owner(&runtime), CastOwner::Standby);
    assert_eq!(player_state(&runtime).mode, PlaybackMode::Idle);

    runtime.shutdown().await;
}

#[tokio::test]
async fn idle_standby_disabled_when_zero_and_skipped_during_active_cast() {
    let disabled = CoreRuntime::new(CoreConfig {
        idle_standby_secs: 0,
        ..CoreConfig::default()
    })
    .await
    .expect("create disabled runtime");
    let base = disabled.last_activity_ms();
    assert!(!disabled.check_idle_standby(base + 10_000_000));
    assert_eq!(cast_owner(&disabled), CastOwner::Shell);
    disabled.shutdown().await;

    let casting = CoreRuntime::new(CoreConfig {
        idle_standby_secs: 1800,
        ..CoreConfig::default()
    })
    .await
    .expect("create casting runtime");
    let _ = casting
        .handle_command(ClientCommand::CastControl {
            tx_id: 10,
            action: CastControlAction::LaunchWebapp,
            app_name: Some(tvos_protocol::WebAppName::Netflix),
        })
        .await;
    assert_eq!(cast_owner(&casting), CastOwner::Webapp);
    let cast_base = casting.last_activity_ms();
    assert!(!casting.check_idle_standby(cast_base + 3_600_000));
    assert_eq!(cast_owner(&casting), CastOwner::Webapp);
    casting.shutdown().await;
}
