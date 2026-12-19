//! `tvos-arbiter` — Display arbitration, PipeWire audio, BlueZ/evdev/uinput input, HDMI-CEC, and Wi-Fi coexistence.

pub mod cec;
pub mod display;
pub mod input;
pub mod network;
pub mod pipewire;

pub use cec::{
    CecController, CecError, LinuxCecController, MockCecController, build_cec_active_source_cmd,
    build_cec_standby_cmd, build_cec_wake_cmd,
};
pub use display::{DisplayState, DisplayStateMachine, TransitionAction, TransitionPlan, is_p2p_allowed};
pub use input::{
    ABS_X, ABS_Y, BTN_LEFT, BTN_RIGHT, BluezDevice, BluezDeviceKind, BluezError,
    BluezPairingPolicy, BluezPairingState, CoexistenceWarning, EV_ABS, EV_KEY, EV_REL, EV_SYN,
    GamepadEvent, GamepadInputAction, InputAbsInfo, InputArbiter, InputEvent, InputId, KBD_NAME,
    POINTER_NAME, REL_WHEEL, REL_X, REL_Y, SCREEN_H, SCREEN_W, SCROLL_KEY_THRESHOLD, SYN_REPORT,
    SeekDirection, SeekSpeedTier, TouchDeltaAccumulator, TouchDeltaOutcome, UinputAbsSetup,
    UinputSetup, VirtualPointerState, build_key_events, build_pointer_move_events, clamp_abs,
    is_valid_bt_mac, map_gamepad_event, map_trigger_seek_speed, navigation_key_to_linux_keycode,
    warn_24ghz_coexistence,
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
