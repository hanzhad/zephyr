use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc;

use tvos_protocol::{
    AbrCap, AudioOutput, CecPowerState, ChannelSummary, ClientCommand, CoreEvent, EpgProgram,
    LocaleCode, NavigationKey, NetworkKind, PlayerSnapshot, SystemStateSnapshot, TvOsHostEvent,
};
use tvos_scene::{NodeType, QuickJsHost, SceneGraph, TV_VIEWPORT_HEIGHT, TV_VIEWPORT_WIDTH};

fn tv_shell_bundle_path() -> PathBuf {
    let client_dir = std::env::var_os("ZEPHYR_CLIENT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../client"));
    client_dir.join("apps/tv-shell/dist/tv-shell.js")
}

fn sample_system_state(lang: LocaleCode) -> SystemStateSnapshot {
    SystemStateSnapshot {
        lang,
        audio_out: AudioOutput::Hdmi,
        cec_state: CecPowerState::On,
        quality_cap: AbrCap::P1080,
        favourites: vec!["ch:ch_stb".to_owned()],
        resume_positions: BTreeMap::new(),
        yt_keys_configured: true,
        yt_signed_in: true,
        yt_profiles: None,
        active_yt_profile_id: None,
        yt_has_channel: None,
        sweettv_signed_in: true,
        device_ip: "127.0.0.1".to_owned(),
        network_kind: NetworkKind::Ethernet,
    }
}

fn sample_channels() -> Vec<ChannelSummary> {
    vec![
        ChannelSummary {
            id: "ch_stb".to_owned(),
            number: 1,
            title: "СТБ HD".to_owned(),
            logo_uri: "cache://logo/ch_stb".to_owned(),
            archive_hours: 168,
            categories: Some(vec!["main".to_owned()]),
            favourite: Some(true),
        },
        ChannelSummary {
            id: "ch_1plus1".to_owned(),
            number: 2,
            title: "1+1 Україна".to_owned(),
            logo_uri: "cache://logo/ch_1plus1".to_owned(),
            archive_hours: 168,
            categories: Some(vec!["main".to_owned()]),
            favourite: Some(false),
        },
    ]
}

#[test]
fn quickjs_globals_timers_and_microtask_drain_work_without_dom() {
    let (tx, rx) = mpsc::channel();
    let mut host = QuickJsHost::new(Some(tx)).expect("init QuickJsHost");

    host.eval(
        r#"
        if (typeof window !== 'undefined') throw new Error('window must not exist');
        if (typeof document !== 'undefined') throw new Error('document must not exist');
        if (globalThis.globalThis !== globalThis) throw new Error('globalThis self-ref missing');
        console.log('boot', { ok: true });
        console.warn('warn test');
        console.error('error test');

        globalThis.__trace = [];
        const cancelMe = setTimeout(() => { globalThis.__trace.push('cancelled'); }, 10);
        clearTimeout(cancelMe);

        setTimeout((label) => {
            globalThis.__trace.push('t1:' + label);
            queueMicrotask(() => {
                globalThis.__trace.push('micro_after_t1');
            });
        }, 25, 'argA');

        let ticks = 0;
        const iv = setInterval(() => {
            ticks += 1;
            globalThis.__trace.push('iv:' + ticks);
            if (ticks >= 2) clearInterval(iv);
        }, 20);

        const unsub = __TVOS_HOST__.onEvent((ev) => {
            globalThis.__trace.push('ev:' + ev.type);
            if (ev.type === 'KEY_INPUT') {
                __TVOS_HOST__.sendCommand({
                    type: 'PLAY_CHANNEL',
                    txId: 7,
                    channelId: 'ch_stb',
                });
                unsub();
            }
        });
        "#,
    )
    .expect("eval test script");

    assert_eq!(host.listener_count(), 1);
    assert_eq!(host.pending_timer_count(), 2);

    assert_eq!(host.pump_timers(19).expect("pump 19"), 0);
    assert_eq!(host.pump_timers(20).expect("pump 20"), 1);
    assert_eq!(host.pump_timers(25).expect("pump 25"), 1);
    assert_eq!(host.pump_timers(40).expect("pump 40"), 1);
    assert_eq!(host.pending_timer_count(), 0);

    host.dispatch_event(&TvOsHostEvent::key_input(NavigationKey::Ok, false))
        .expect("dispatch KEY_INPUT");
    assert_eq!(host.listener_count(), 0);

    let cmd = rx.try_recv().expect("command emitted");
    assert_eq!(
        cmd,
        ClientCommand::PlayChannel {
            tx_id: 7,
            channel_id: "ch_stb".to_owned(),
            start_timestamp_ms: None,
        }
    );
    assert!(
        host.drain_commands().is_empty(),
        "commands sent to mpsc::Sender must not be retained in emitted_commands"
    );

    host.eval(
        r#"
        const expected = ['iv:1', 't1:argA', 'micro_after_t1', 'iv:2', 'ev:KEY_INPUT'];
        if (JSON.stringify(globalThis.__trace) !== JSON.stringify(expected)) {
            throw new Error('Unexpected trace: ' + JSON.stringify(globalThis.__trace));
        }
        "#,
    )
    .expect("verify execution trace");
}

#[test]
fn quickjs_update_style_null_and_undefined_reset_fields() {
    let mut host = QuickJsHost::new(None).expect("init QuickJsHost");
    host.eval(
        r#"
        __TVOS_HOST__.flushOps([
            [1, 1, { width: 400, height: 120, backgroundColor: 0x112233FF, opacity: 0.5 }],
            [4, 1, { backgroundColor: null, width: undefined }]
        ]);
        "#,
    )
    .expect("flush ops with null/undefined resets");

    let ops = host.drain_ops();
    assert_eq!(ops.len(), 2);

    let mut scene = SceneGraph::default();
    scene.apply_ops(ops, 100);
    let node = scene.node(1).expect("node 1 exists");
    assert_eq!(node.style.view.background_color, None);
    assert_eq!(node.style.view.width, None);
    assert_eq!(node.style.view.opacity, Some(0.5));
    assert!(scene.is_layout_dirty());

    // Exercise ops 2, 3, 5, 6, 7, 8, 9, 10 end-to-end from QuickJS
    host.eval(
        r#"
        __TVOS_HOST__.flushOps([
            [7, 0, 1],
            [2, 2, 'Hello', { fontSize: 24 }, 1],
            [3, 3, 'cache://logo/a', { width: 80, height: 45 }],
            [7, 1, 2],
            [8, 1, 3, 2],
            [5, 2, 'Привет'],
            [6, 3, 'cache://logo/b'],
            [9, 1, 2],
            [10, 2]
        ]);
        "#,
    )
    .expect("flush remaining ops");

    scene.apply_ops(host.drain_ops(), 200);
    assert!(scene.node(2).is_none());
    assert_eq!(scene.node(3).expect("node 3").src, "cache://logo/b");
    assert_eq!(scene.node(1).expect("node 1").children, vec![3]);
}

#[test]
fn real_tv_shell_bundle_mounts_handles_events_and_emits_play_channel() {
    let bundle_path = tv_shell_bundle_path();
    if !bundle_path.exists() {
        eprintln!(
            "SKIP real_tv_shell_bundle_mounts_handles_events_and_emits_play_channel: optional built artifact missing at {} (build @tvos/tv-shell or set ZEPHYR_CLIENT_DIR)",
            bundle_path.display()
        );
        return;
    }

    let (cmd_tx, cmd_rx) = mpsc::channel();
    let mut host = QuickJsHost::new(Some(cmd_tx)).expect("init QuickJsHost");
    host.set_now_ms(1_700_000_000_000);
    host.eval_file(&bundle_path).expect("evaluate tv-shell.js");

    let mut scene = SceneGraph::default();
    scene.apply_ops(host.drain_ops(), 0);
    let boxes = scene.ensure_layout().expect("initial layout");
    assert_eq!(boxes[&0].width, TV_VIEWPORT_WIDTH as f32);
    assert_eq!(boxes[&0].height, TV_VIEWPORT_HEIGHT as f32);
    assert!(scene.node_count() > 5, "tv-shell must mount initial nodes");

    // 1. Send SYSTEM_STATE (lang: "en")
    host.dispatch_event(&TvOsHostEvent::from(CoreEvent::SystemState {
        system: sample_system_state(LocaleCode::En),
    }))
    .expect("dispatch SYSTEM_STATE");

    // 2. Send WELCOME
    host.dispatch_event(&TvOsHostEvent::from(CoreEvent::welcome(
        PlayerSnapshot::idle(1_700_000_000_000),
        sample_channels(),
    )))
    .expect("dispatch WELCOME");

    // 3. Send EPG_SLICE
    host.dispatch_event(&TvOsHostEvent::from(CoreEvent::EpgSlice {
        channel_id: "ch_stb".to_owned(),
        programs: vec![EpgProgram {
            id: "prog_1".to_owned(),
            channel_id: "ch_stb".to_owned(),
            title: "Новини СТБ".to_owned(),
            subtitle: Some("Прямий ефір".to_owned()),
            start_ms: 1_699_999_000_000,
            end_ms: 1_700_003_600_000,
            poster_uri: Some("cache://poster/prog_1".to_owned()),
            can_archive: Some(true),
        }],
        request_id: None,
        stale: None,
        revalidating: None,
        fetched_at_ms: None,
    }))
    .expect("dispatch EPG_SLICE");

    // 4. KEY_INPUT: OK on Home opens SWEET.TV (creating Image channel logos + View/Text nodes)
    host.dispatch_event(&TvOsHostEvent::key_input(NavigationKey::Ok, false))
        .expect("dispatch OK -> sweettv");
    host.pump_timers(1_700_000_000_050).expect("pump timers");
    scene.apply_ops(host.drain_ops(), 50);
    scene.ensure_layout().expect("layout sweettv screen");

    let mut view_count = 0usize;
    let mut text_count = 0usize;
    let mut image_count = 0usize;
    for id in 1..=2000u64 {
        if let Some(n) = scene.node(id) {
            match n.node_type {
                NodeType::View => view_count += 1,
                NodeType::Text => text_count += 1,
                NodeType::Image => image_count += 1,
                NodeType::Root => {}
            }
        }
    }
    assert!(view_count > 0, "expected View nodes in scene");
    assert!(text_count > 0, "expected Text nodes in scene");
    assert!(image_count > 0, "expected Image nodes on SWEET.TV screen");

    // 5. KEY_INPUT: OK on focused SWEET.TV channel card -> emits PLAY_CHANNEL
    host.dispatch_event(&TvOsHostEvent::key_input(NavigationKey::Ok, false))
        .expect("dispatch OK -> PLAY_CHANNEL");
    host.pump_timers(1_700_000_000_100).expect("pump timers");
    scene.apply_ops(host.drain_ops(), 100);

    let mut emitted = Vec::new();
    while let Ok(cmd) = cmd_rx.try_recv() {
        emitted.push(cmd);
    }
    assert!(
        emitted.iter().any(|c| matches!(
            c,
            ClientCommand::PlayChannel { channel_id, .. } if channel_id == "ch_stb"
        )),
        "expected PLAY_CHANNEL for ch_stb, got {emitted:?}"
    );

    // 6. KEY_INPUT: INFO -> BACK -> HOME
    for key in [NavigationKey::Info, NavigationKey::Back, NavigationKey::Home] {
        host.dispatch_event(&TvOsHostEvent::key_input(key, false))
            .expect("dispatch nav key");
        host.pump_timers(1_700_000_000_200).expect("pump timers");
        scene.apply_ops(host.drain_ops(), 200);
        scene.ensure_layout().expect("layout after nav key");
    }
}
