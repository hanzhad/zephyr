use tvos_arbiter::{
    ArbitratorError, BluezDeviceKind, CastOwner, CecController, CecError, DisplayArbitrator,
    DisplayState, DisplayStateMachine, GamepadEvent, GamepadInputAction, InputArbiter, InputEvent,
    MockAudioBackend, MockCecController, MockNetworkController, NetworkController, NetworkStatus,
    PIPEWIRE_QUANTUM, PIPEWIRE_SAMPLE_RATE_HZ, PipeWireController, SCROLL_KEY_THRESHOLD,
    SeekDirection, SeekSpeedTier, SinkKind, TransitionAction, UinputAbsSetup, UinputSetup,
    WifiBand, build_cec_standby_cmd, build_cec_wake_cmd, build_key_events,
    build_pointer_move_events, init_pipewire, is_p2p_allowed, parse_ipv4_from_ip_output,
    parse_wifi_band_from_iw_output, parse_wpctl_sinks, pipewire_headers_version,
    pipewire_library_version, warn_24ghz_coexistence,
};
use tvos_protocol::{
    AudioOutput, CecPowerState, NavigationKey, NetworkKind, TouchDeltaFrame, WebAppName,
};

#[test]
fn display_state_machine_p2p_truth_table_and_transitions() {
    let all_states = [
        DisplayState::Shell,
        DisplayState::AirPlay,
        DisplayState::Miracast,
        DisplayState::WebApp,
        DisplayState::Standby,
    ];
    for state in all_states {
        for playing in [false, true] {
            for hotspot in [false, true] {
                let expected = state == DisplayState::Shell && !playing && !hotspot;
                assert_eq!(is_p2p_allowed(state, playing, hotspot), expected);
            }
        }
    }

    let sm = DisplayStateMachine::new();
    assert_eq!(sm.display_state(), DisplayState::Shell);
    assert!(sm.is_p2p_allowed(false, false));

    // WebApp -> AirPlay stops web-app@netflix.service before DrawSplash and does not start Shell
    sm.acquire_cast(CastOwner::Webapp, "panel", None, Some(WebAppName::Netflix))
        .unwrap();
    assert_eq!(sm.display_state(), DisplayState::WebApp);
    assert!(!sm.is_p2p_allowed(false, false));

    let air_snap = sm
        .acquire_cast(CastOwner::Airplay, "airplay", Some("iPhone"), None)
        .unwrap();
    assert_eq!(air_snap.owner, CastOwner::Airplay);
    let plan = sm.last_plan().unwrap();
    let stop_idx = plan
        .actions
        .iter()
        .position(|a| matches!(a, TransitionAction::StopUnit(u) if u == "web-app@netflix.service"))
        .unwrap();
    let splash_idx = plan
        .actions
        .iter()
        .position(|a| matches!(a, TransitionAction::DrawSplash))
        .unwrap();
    assert!(stop_idx < splash_idx);
    assert!(!plan
        .actions
        .iter()
        .any(|a| matches!(a, TransitionAction::StartUnit(u) if u == "tvos-shell.service")));
    assert!(plan.actions.contains(&TransitionAction::P2pPause));

    // Concurrent Miracast rejected with Busy while AirPlay holds lease
    assert_eq!(
        sm.acquire_cast(CastOwner::Miracast, "miracast", None, None),
        Err(ArbitratorError::Busy {
            holder: "airplay".into()
        })
    );

    // Wrong holder cannot release without force=true
    assert!(matches!(
        sm.release_cast("other", false),
        Err(ArbitratorError::PermissionDenied { .. })
    ));

    let back = sm.release_cast("airplay", false).unwrap();
    assert_eq!(back.owner, CastOwner::Shell);
    let rel_plan = sm.last_plan().unwrap();
    assert!(rel_plan
        .actions
        .contains(&TransitionAction::AcquireDrmMaster));
    assert!(!rel_plan
        .actions
        .iter()
        .any(|a| matches!(a, TransitionAction::StartUnit(u) if u == "tvos-shell.service")));
    assert!(rel_plan.actions.contains(&TransitionAction::P2pResume));

    // Standby -> Wake exact action sequence
    sm.acquire_cast(CastOwner::Standby, "power", None, None)
        .unwrap();
    let sb = sm.last_plan().unwrap();
    assert_eq!(
        sb.actions,
        vec![
            TransitionAction::Flush,
            TransitionAction::ReleaseDrmMaster,
            TransitionAction::CecStandby,
            TransitionAction::KmsDpms(false),
            TransitionAction::SetGovernor("powersave".into()),
            TransitionAction::P2pPause,
        ]
    );

    sm.release_cast("power", false).unwrap();
    let wk = sm.last_plan().unwrap();
    assert_eq!(
        wk.actions,
        vec![
            TransitionAction::SetGovernor("ondemand".into()),
            TransitionAction::KmsDpms(true),
            TransitionAction::CecWake,
            TransitionAction::AcquireDrmMaster,
            TransitionAction::P2pResume,
        ]
    );
}

#[test]
fn pipewire_c_linkage_and_hdmi_headphones_48khz_quantum_1024() {
    assert!(init_pipewire());
    let lib_ver = pipewire_library_version();
    let hdr_ver = pipewire_headers_version();
    assert!(!lib_ver.is_empty());
    assert!(!hdr_ver.is_empty());

    let backend = MockAudioBackend::with_pi_sinks();
    let sinks = parse_wpctl_sinks(
        "\
Audio
 ├─ Sinks:
 │  *   47. Built-in Audio Stereo               [vol: 0.40]
 │      48. Built-in Audio Digital Stereo (HDMI) [vol: 0.40]
 └─ Streams:
        60. kodi.bin:output_FL
",
    );
    assert_eq!(sinks.len(), 2);
    assert_eq!(sinks[0].kind, SinkKind::Headphones);
    assert_eq!(sinks[1].kind, SinkKind::Hdmi);

    let pw = PipeWireController::new(backend);
    assert_eq!(pw.library_version(), lib_ver);
    assert_eq!(pw.headers_version(), hdr_ver);

    let res_hp = pw.switch_output(AudioOutput::Headphones, true).unwrap();
    assert_eq!(res_hp.output, AudioOutput::Headphones);
    assert_eq!(res_hp.sink_id, 47);
    assert_eq!(res_hp.sample_rate_hz, PIPEWIRE_SAMPLE_RATE_HZ);
    assert_eq!(res_hp.quantum, PIPEWIRE_QUANTUM);
    assert_eq!(pw.current_output(), AudioOutput::Headphones);

    let res_hdmi = pw.switch_output(AudioOutput::Hdmi, false).unwrap();
    assert_eq!(res_hdmi.sink_id, 48);
    assert_eq!(pw.current_output(), AudioOutput::Hdmi);

    let cmds = pw.backend().commands();
    assert!(cmds.contains(&vec!["wpctl".into(), "set-default".into(), "47".into()]));
    assert!(cmds.contains(&vec![
        "wpctl".into(),
        "set-volume".into(),
        "47".into(),
        "1.00".into()
    ]));
    assert!(cmds.contains(&vec!["wpctl".into(), "set-default".into(), "48".into()]));
    assert!(cmds.contains(&vec![
        "pw-metadata".into(),
        "-n".into(),
        "settings".into(),
        "0".into(),
        "clock.force-rate".into(),
        "48000".into()
    ]));
    assert!(cmds.contains(&vec![
        "pw-metadata".into(),
        "-n".into(),
        "settings".into(),
        "0".into(),
        "clock.force-quantum".into(),
        "1024".into()
    ]));
}

#[test]
fn input_arbiter_uinput_structs_gamepad_l2_r2_touch_scroll_and_bluez_coexistence() {
    assert_eq!(std::mem::size_of::<InputEvent>(), 24);
    assert_eq!(std::mem::size_of::<UinputSetup>(), 92);
    assert_eq!(std::mem::size_of::<UinputAbsSetup>(), 28);

    let move_ev = build_pointer_move_events(0.5, 0.5);
    assert_eq!(move_ev.len(), 3);
    assert_eq!(move_ev[0].to_le_bytes().len(), 24);
    assert_eq!(build_key_events(28, true, true).len(), 4);

    let arbiter = InputArbiter::new();

    // Gamepad -> NavigationKey
    assert_eq!(
        arbiter.map_gamepad(GamepadEvent::DpadUp),
        GamepadInputAction::Key(NavigationKey::Up)
    );
    assert_eq!(
        arbiter.map_gamepad(GamepadEvent::South),
        GamepadInputAction::Key(NavigationKey::Ok)
    );
    assert_eq!(
        arbiter.map_gamepad(GamepadEvent::East),
        GamepadInputAction::Key(NavigationKey::Back)
    );
    assert_eq!(
        arbiter.map_gamepad(GamepadEvent::Guide),
        GamepadInputAction::Key(NavigationKey::Home)
    );
    assert_eq!(
        arbiter.map_gamepad(GamepadEvent::L1),
        GamepadInputAction::Key(NavigationKey::Prev)
    );
    assert_eq!(
        arbiter.map_gamepad(GamepadEvent::R1),
        GamepadInputAction::Key(NavigationKey::Next)
    );

    // L2/R2 analog trigger seek curve (1x / 2x / 4x / 8x)
    assert_eq!(
        arbiter.map_gamepad(GamepadEvent::L2(10)),
        GamepadInputAction::Seek {
            direction: SeekDirection::Backward,
            speed: None
        }
    );
    assert_eq!(
        arbiter.map_gamepad(GamepadEvent::R2(32)),
        GamepadInputAction::Seek {
            direction: SeekDirection::Forward,
            speed: Some(SeekSpeedTier::X1)
        }
    );
    assert_eq!(
        arbiter.map_gamepad(GamepadEvent::R2(100)),
        GamepadInputAction::Seek {
            direction: SeekDirection::Forward,
            speed: Some(SeekSpeedTier::X2)
        }
    );
    assert_eq!(
        arbiter.map_gamepad(GamepadEvent::L2(170)),
        GamepadInputAction::Seek {
            direction: SeekDirection::Backward,
            speed: Some(SeekSpeedTier::X4)
        }
    );
    assert_eq!(
        arbiter.map_gamepad(GamepadEvent::R2(255)),
        GamepadInputAction::Seek {
            direction: SeekDirection::Forward,
            speed: Some(SeekSpeedTier::X8)
        }
    );

    // 0x01 TOUCH_DELTA pointer & SCROLL_KEY_THRESHOLD = 24
    assert_eq!(SCROLL_KEY_THRESHOLD, 24);
    let partial = arbiter.process_touch_delta(TouchDeltaFrame {
        tap: false,
        phase_end: false,
        right_click: false,
        scroll: true,
        dx: 0,
        dy: 12,
    });
    assert!(partial.keys.is_empty());

    let crossed = arbiter.process_touch_delta(TouchDeltaFrame {
        tap: false,
        phase_end: false,
        right_click: false,
        scroll: true,
        dx: 0,
        dy: 36,
    });
    // 12 + 36 = 48 -> 2 Down keys
    assert_eq!(crossed.keys, vec![NavigationKey::Down, NavigationKey::Down]);

    let tap_out = arbiter.process_touch_delta(TouchDeltaFrame {
        tap: true,
        phase_end: true,
        right_click: false,
        scroll: false,
        dx: 0,
        dy: 0,
    });
    assert_eq!(tap_out.keys, vec![NavigationKey::Ok]);

    let move_out = arbiter.process_touch_delta(TouchDeltaFrame {
        tap: false,
        phase_end: false,
        right_click: false,
        scroll: false,
        dx: 100,
        dy: -50,
    });
    assert!(move_out.pointer.visible);
    assert!(move_out.pointer.pressed);
    assert_eq!(move_out.pointer.x, 1060.0);
    assert_eq!(move_out.pointer.y, 490.0);

    // BlueZ pairing + 2.4 GHz vs 5 GHz coexistence policy
    assert!(arbiter
        .pair_bluetooth("invalid", "Bad", BluezDeviceKind::Gamepad)
        .is_err());
    arbiter
        .pair_bluetooth("AA:BB:CC:DD:EE:FF", "Xbox Pad", BluezDeviceKind::Gamepad)
        .unwrap();
    arbiter
        .set_bluetooth_connected("AA:BB:CC:DD:EE:FF", true)
        .unwrap();

    let warn_24 = arbiter.check_wifi_coexistence(WifiBand::Band24Ghz);
    assert!(warn_24.is_some());
    assert_eq!(warn_24.unwrap().recommended_wifi_band, WifiBand::Band5Ghz);
    assert!(arbiter.check_wifi_coexistence(WifiBand::Band5Ghz).is_none());
    assert!(warn_24ghz_coexistence(true, false, WifiBand::Band24Ghz).is_some());
    assert!(warn_24ghz_coexistence(true, true, WifiBand::Band5Ghz).is_none());
}

#[test]
fn cec_and_network_controllers_and_mocks() {
    assert_eq!(
        build_cec_standby_cmd("/dev/cec0"),
        vec!["cec-ctl", "-d", "/dev/cec0", "--to", "0", "--standby"]
    );
    assert_eq!(
        build_cec_wake_cmd("/dev/cec0"),
        vec!["cec-ctl", "-d", "/dev/cec0", "--to", "0", "--image-view-on"]
    );

    let cec = MockCecController::new(CecPowerState::On);
    assert_eq!(cec.power_state(), CecPowerState::On);
    assert_eq!(cec.standby().unwrap(), CecPowerState::Standby);
    assert_eq!(cec.wake().unwrap(), CecPowerState::On);
    cec.set_active_source().unwrap();
    assert_eq!(cec.history(), vec!["standby", "wake", "active_source"]);

    cec.set_available(false);
    assert!(matches!(cec.standby(), Err(CecError::Unavailable(_))));

    assert_eq!(
        parse_ipv4_from_ip_output("3: wlan0    inet 192.168.1.77/24 brd 192.168.1.255"),
        Some("192.168.1.77".into())
    );
    assert_eq!(
        parse_wifi_band_from_iw_output("Connected to aa:bb\n\tfreq: 5180.0\n"),
        WifiBand::Band5Ghz
    );
    assert_eq!(
        parse_wifi_band_from_iw_output("Connected to aa:bb\n\tfreq: 2437.0\n"),
        WifiBand::Band24Ghz
    );

    let net = MockNetworkController::new(NetworkStatus {
        device_ip: "10.0.0.5".into(),
        network_kind: NetworkKind::Wifi,
        wifi_band: WifiBand::Band5Ghz,
        hotspot_active: false,
    });
    assert_eq!(net.device_ip(), "10.0.0.5");
    assert_eq!(net.network_kind(), NetworkKind::Wifi);
    assert_eq!(net.wifi_band(), WifiBand::Band5Ghz);
    assert!(!net.hotspot_active());
}
