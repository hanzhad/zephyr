//! `tvos-arbiter` — Display arbitration, PipeWire audio, BlueZ/evdev/uinput input, HDMI-CEC, and Wi-Fi coexistence.

pub mod cec;
pub mod display;
pub mod input;
pub mod network;
pub mod pipewire;

pub use cec::{
    CEC_OP_USER_CONTROL_PRESSED, CEC_OP_USER_CONTROL_RELEASED, CecController, CecError,
    CecKeyDecoder, LinuxCecController, MockCecController, build_cec_active_source_cmd,
    build_cec_standby_cmd, build_cec_wake_cmd, cec_ui_code_to_inbound_key, parse_cec_frame,
    parse_cec_log_line,
};
pub use display::{DisplayState, DisplayStateMachine, TransitionAction, TransitionPlan, is_p2p_allowed};
pub use input::{
    ABS_X, ABS_Y, BTN_LEFT, BTN_RIGHT, BluezDevice, BluezDeviceKind, BluezError,
    BluezPairingPolicy, BluezPairingState, CoexistenceWarning, EV_ABS, EV_KEY, EV_REL, EV_SYN,
    EvdevEventLayout, EvdevKeyReader, GamepadEvent, GamepadInputAction, InboundKey,
    InboundKeyAction, InboundKeyEvent, InboundKeySource, InputAbsInfo, InputArbiter, InputEvent,
    InputId, KBD_NAME, KEY_0, KEY_1, KEY_2, KEY_3, KEY_4, KEY_5, KEY_6, KEY_7, KEY_8, KEY_9,
    KEY_BACK, KEY_CHANNELDOWN, KEY_CHANNELUP, KEY_DOWN, KEY_ENTER, KEY_ESC, KEY_FASTFORWARD,
    KEY_HOME, KEY_HOMEPAGE, KEY_INFO, KEY_LEFT, KEY_MENU, KEY_MUTE, KEY_NEXTSONG, KEY_OK,
    KEY_PAUSE, KEY_PLAY, KEY_PLAYPAUSE, KEY_PREVIOUSSONG, KEY_REWIND, KEY_RIGHT, KEY_STOP, KEY_UP,
    KEY_VOLUMEDOWN, KEY_VOLUMEUP, POINTER_NAME, REL_WHEEL, REL_X, REL_Y, SCREEN_H, SCREEN_W,
    SCROLL_KEY_THRESHOLD, SYN_REPORT, SeekDirection, SeekSpeedTier, TouchDeltaAccumulator,
    TouchDeltaOutcome, UinputAbsSetup, UinputSetup, VirtualPointerState, build_key_events,
    build_pointer_move_events, clamp_abs, is_valid_bt_mac, linux_keycode_to_inbound_key,
    map_gamepad_event, map_trigger_seek_speed, navigation_key_to_linux_keycode,
    parse_evdev_key_event, warn_24ghz_coexistence,
};
pub use network::{
    MockNetworkController, NetworkController, NetworkStatus, SystemNetworkController, WifiBand,
    build_ip_addr_cmd, build_iw_link_cmd, parse_ipv4_from_ip_output, parse_wifi_band_from_iw_output,
};
pub use pipewire::{
    AudioSwitchBackend, AudioSwitchOutcome, MockAudioBackend, PIPEWIRE_MAX_QUANTUM,
    PIPEWIRE_MIN_QUANTUM, PIPEWIRE_QUANTUM, PIPEWIRE_SAMPLE_RATE_HZ, PipeWireController,
    PipeWireError, SinkKind, WpctlAudioBackend, WpctlSink, build_clock_quantum_cmd,
    build_clock_rate_cmd, build_set_default_cmd, build_set_volume_cmd, init_pipewire,
    parse_wpctl_sinks, pick_sink_id, pipewire_headers_version, pipewire_library_version,
};
pub use tvos_protocol::{ArbitratorError, CastOwner, CastStateSnapshot, DisplayArbitrator};
