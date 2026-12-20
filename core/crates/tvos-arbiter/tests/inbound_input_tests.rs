use std::io::{Cursor, ErrorKind};

use tvos_arbiter::{
    CEC_OP_USER_CONTROL_PRESSED, CEC_OP_USER_CONTROL_RELEASED, CecKeyDecoder, EV_KEY, EV_REL,
    EV_SYN, EvdevEventLayout, EvdevKeyReader, InboundKey, InboundKeyAction, InboundKeyEvent,
    InboundKeySource, InputEvent, KEY_0, KEY_1, KEY_2, KEY_3, KEY_4, KEY_5, KEY_6, KEY_7, KEY_8,
    KEY_9, KEY_BACK, KEY_CHANNELDOWN, KEY_CHANNELUP, KEY_DOWN, KEY_ENTER, KEY_ESC, KEY_FASTFORWARD,
    KEY_HOME, KEY_HOMEPAGE, KEY_INFO, KEY_LEFT, KEY_MENU, KEY_MUTE, KEY_OK, KEY_PAUSE, KEY_PLAY,
    KEY_PLAYPAUSE, KEY_REWIND, KEY_RIGHT, KEY_STOP, KEY_UP, KEY_VOLUMEDOWN, KEY_VOLUMEUP, REL_X,
    SYN_REPORT, cec_ui_code_to_inbound_key, linux_keycode_to_inbound_key, parse_cec_frame,
    parse_cec_log_line, parse_evdev_key_event,
};
use tvos_protocol::{NavigationKey, TvOsHostEvent};

#[test]
fn evdev_keycodes_map_all_remote_keys_and_actions() {
    let cases: &[(u16, InboundKey)] = &[
        (KEY_UP, InboundKey::Navigation(NavigationKey::Up)),
        (KEY_DOWN, InboundKey::Navigation(NavigationKey::Down)),
        (KEY_LEFT, InboundKey::Navigation(NavigationKey::Left)),
        (KEY_RIGHT, InboundKey::Navigation(NavigationKey::Right)),
        (KEY_ENTER, InboundKey::Navigation(NavigationKey::Ok)),
        (KEY_OK, InboundKey::Navigation(NavigationKey::Ok)),
        (KEY_BACK, InboundKey::Navigation(NavigationKey::Back)),
        (KEY_ESC, InboundKey::Navigation(NavigationKey::Back)),
        (KEY_HOME, InboundKey::Navigation(NavigationKey::Home)),
        (KEY_HOMEPAGE, InboundKey::Navigation(NavigationKey::Home)),
        (
            KEY_PLAYPAUSE,
            InboundKey::Navigation(NavigationKey::PlayPause),
        ),
        (KEY_PLAY, InboundKey::Play),
        (KEY_PAUSE, InboundKey::Pause),
        (KEY_STOP, InboundKey::Stop),
        (KEY_REWIND, InboundKey::Rewind),
        (KEY_FASTFORWARD, InboundKey::FastForward),
        (KEY_VOLUMEUP, InboundKey::VolumeUp),
        (KEY_VOLUMEDOWN, InboundKey::VolumeDown),
        (KEY_MUTE, InboundKey::Navigation(NavigationKey::Mute)),
        (KEY_CHANNELUP, InboundKey::ChannelUp),
        (KEY_CHANNELDOWN, InboundKey::ChannelDown),
        (KEY_MENU, InboundKey::Navigation(NavigationKey::Menu)),
        (KEY_INFO, InboundKey::Navigation(NavigationKey::Info)),
        (KEY_0, InboundKey::Digit(0)),
        (KEY_1, InboundKey::Digit(1)),
        (KEY_2, InboundKey::Digit(2)),
        (KEY_3, InboundKey::Digit(3)),
        (KEY_4, InboundKey::Digit(4)),
        (KEY_5, InboundKey::Digit(5)),
        (KEY_6, InboundKey::Digit(6)),
        (KEY_7, InboundKey::Digit(7)),
        (KEY_8, InboundKey::Digit(8)),
        (KEY_9, InboundKey::Digit(9)),
    ];

    for &(code, expected_key) in cases {
        assert_eq!(linux_keycode_to_inbound_key(code), Some(expected_key));
        for (value, expected_action) in [
            (1, InboundKeyAction::Press),
            (2, InboundKeyAction::Repeat),
            (0, InboundKeyAction::Release),
        ] {
            let parsed = parse_evdev_key_event(InputEvent::new(EV_KEY, code, value));
            assert_eq!(
                parsed,
                Some(InboundKeyEvent {
                    source: InboundKeySource::Evdev,
                    key: expected_key,
                    action: expected_action,
                    raw_code: code,
                })
            );
        }
    }

    // Non-EV_KEY, unknown keycode, and out-of-range value are ignored.
    assert_eq!(
        parse_evdev_key_event(InputEvent::new(EV_SYN, SYN_REPORT, 0)),
        None
    );
    assert_eq!(parse_evdev_key_event(InputEvent::new(EV_REL, REL_X, 5)), None);
    assert_eq!(parse_evdev_key_event(InputEvent::new(EV_KEY, 9999, 1)), None);
    assert_eq!(
        parse_evdev_key_event(InputEvent::new(EV_KEY, KEY_UP, 3)),
        None
    );
}

#[test]
fn evdev_reader_parses_64bit_and_32bit_in_memory_streams() {
    let raw_events = [
        InputEvent {
            tv_sec: 1_700_000_001,
            tv_usec: 123_456,
            type_: EV_KEY,
            code: KEY_UP,
            value: 1,
        },
        InputEvent::new(EV_SYN, SYN_REPORT, 0),
        InputEvent::new(EV_KEY, KEY_UP, 2),
        InputEvent::new(EV_KEY, KEY_UP, 0),
        InputEvent::new(EV_KEY, KEY_5, 1),
    ];

    // 64-bit (24-byte) stream
    let mut bytes_64 = Vec::new();
    for ev in raw_events {
        bytes_64.extend_from_slice(&ev.to_le_bytes());
    }
    let mut reader_64 = EvdevKeyReader::new(Cursor::new(bytes_64), EvdevEventLayout::Bit64);
    let decoded_64 = reader_64.drain_key_events().unwrap();
    assert_eq!(decoded_64.len(), 4);
    assert_eq!(decoded_64[0].key, InboundKey::Navigation(NavigationKey::Up));
    assert_eq!(decoded_64[0].action, InboundKeyAction::Press);
    assert_eq!(decoded_64[1].action, InboundKeyAction::Repeat);
    assert_eq!(decoded_64[2].action, InboundKeyAction::Release);
    assert_eq!(decoded_64[3].key, InboundKey::Digit(5));

    // 32-bit (16-byte) stream
    let mut bytes_32 = Vec::new();
    for ev in raw_events {
        bytes_32.extend_from_slice(&ev.to_le_bytes_32());
    }
    let mut reader_32 = EvdevKeyReader::new(Cursor::new(bytes_32), EvdevEventLayout::Bit32);
    let decoded_32 = reader_32.drain_key_events().unwrap();
    assert_eq!(decoded_32, decoded_64);

    // Truncated trailing bytes return UnexpectedEof.
    let mut truncated = EvdevKeyReader::new(Cursor::new(vec![0u8; 10]), EvdevEventLayout::Bit64);
    let err = truncated.next_key_event().unwrap_err();
    assert_eq!(err.kind(), ErrorKind::UnexpectedEof);

    // Host event conversion: press/repeat emit KEY_INPUT, release and non-nav return None.
    assert_eq!(
        decoded_64[0].to_host_event(),
        Some(TvOsHostEvent::key_input(NavigationKey::Up, false))
    );
    assert_eq!(
        decoded_64[1].to_host_event(),
        Some(TvOsHostEvent::key_input(NavigationKey::Up, true))
    );
    assert_eq!(decoded_64[2].to_host_event(), None);
    assert_eq!(decoded_64[3].to_host_event(), None);
}

#[test]
fn cec_frames_decode_all_remote_keys_and_release() {
    let cases: &[(u8, InboundKey)] = &[
        (0x00, InboundKey::Navigation(NavigationKey::Ok)),
        (0x01, InboundKey::Navigation(NavigationKey::Up)),
        (0x02, InboundKey::Navigation(NavigationKey::Down)),
        (0x03, InboundKey::Navigation(NavigationKey::Left)),
        (0x04, InboundKey::Navigation(NavigationKey::Right)),
        (0x09, InboundKey::Navigation(NavigationKey::Home)),
        (0x0A, InboundKey::Navigation(NavigationKey::Menu)),
        (0x0B, InboundKey::Navigation(NavigationKey::Menu)),
        (0x0D, InboundKey::Navigation(NavigationKey::Back)),
        (0x20, InboundKey::Digit(0)),
        (0x21, InboundKey::Digit(1)),
        (0x22, InboundKey::Digit(2)),
        (0x23, InboundKey::Digit(3)),
        (0x24, InboundKey::Digit(4)),
        (0x25, InboundKey::Digit(5)),
        (0x26, InboundKey::Digit(6)),
        (0x27, InboundKey::Digit(7)),
        (0x28, InboundKey::Digit(8)),
        (0x29, InboundKey::Digit(9)),
        (0x30, InboundKey::ChannelUp),
        (0x31, InboundKey::ChannelDown),
        (0x35, InboundKey::Navigation(NavigationKey::Info)),
        (0x41, InboundKey::VolumeUp),
        (0x42, InboundKey::VolumeDown),
        (0x43, InboundKey::Navigation(NavigationKey::Mute)),
        (0x44, InboundKey::Play),
        (0x45, InboundKey::Stop),
        (0x46, InboundKey::Pause),
        (0x48, InboundKey::Rewind),
        (0x49, InboundKey::FastForward),
        (0x4B, InboundKey::Navigation(NavigationKey::Next)),
        (0x4C, InboundKey::Navigation(NavigationKey::Prev)),
        (0x60, InboundKey::Play),
        (0x61, InboundKey::Navigation(NavigationKey::PlayPause)),
    ];

    let mut decoder = CecKeyDecoder::new();
    for &(ui_code, expected_key) in cases {
        assert_eq!(cec_ui_code_to_inbound_key(ui_code), Some(expected_key));

        let press = decoder.decode_frame(&[0x04, CEC_OP_USER_CONTROL_PRESSED, ui_code]);
        assert_eq!(
            press,
            Some(InboundKeyEvent {
                source: InboundKeySource::HdmiCec,
                key: expected_key,
                action: InboundKeyAction::Press,
                raw_code: u16::from(ui_code),
            })
        );

        let repeat = decoder.decode_frame(&[0x04, CEC_OP_USER_CONTROL_PRESSED, ui_code]);
        assert_eq!(
            repeat,
            Some(InboundKeyEvent {
                source: InboundKeySource::HdmiCec,
                key: expected_key,
                action: InboundKeyAction::Repeat,
                raw_code: u16::from(ui_code),
            })
        );

        let release = decoder.decode_frame(&[0x04, CEC_OP_USER_CONTROL_RELEASED]);
        assert_eq!(
            release,
            Some(InboundKeyEvent {
                source: InboundKeySource::HdmiCec,
                key: expected_key,
                action: InboundKeyAction::Release,
                raw_code: u16::from(ui_code),
            })
        );
    }

    // Release without prior press and unrelated opcodes return None.
    assert_eq!(parse_cec_frame(&[0x04, CEC_OP_USER_CONTROL_RELEASED], None), None);
    assert_eq!(parse_cec_frame(&[0x04, 0x36], None), None);
    assert_eq!(parse_cec_frame(&[0x04], None), None);
}

#[test]
fn cec_log_lines_parse_cec_client_and_cec_ctl_formats() {
    let log = concat!(
        "TRAFFIC: [  1001] >> 04:44:01\n",
        "TRAFFIC: [  1050] >> 04:45\n",
        "DEBUG: [  2001] key pressed: select (0)\n",
        "DEBUG: [  2050] key released: select (0)\n",
        "Received from TV to Playback Device 1 (0 to 4): USER_CONTROL_PRESSED (0x44): ui-cmd: volume-up (0x41)\n",
        "Received from TV to Playback Device 1 (0 to 4): USER_CONTROL_RELEASED (0x45)\n",
        "NOTICE: [  3000] polling device 0\n",
    );

    let mut decoder = CecKeyDecoder::new();
    let events = decoder
        .decode_log_reader(Cursor::new(log.as_bytes()))
        .unwrap();

    assert_eq!(
        events,
        vec![
            InboundKeyEvent {
                source: InboundKeySource::HdmiCec,
                key: InboundKey::Navigation(NavigationKey::Up),
                action: InboundKeyAction::Press,
                raw_code: 0x01,
            },
            InboundKeyEvent {
                source: InboundKeySource::HdmiCec,
                key: InboundKey::Navigation(NavigationKey::Up),
                action: InboundKeyAction::Release,
                raw_code: 0x01,
            },
            InboundKeyEvent {
                source: InboundKeySource::HdmiCec,
                key: InboundKey::Navigation(NavigationKey::Ok),
                action: InboundKeyAction::Press,
                raw_code: 0x00,
            },
            InboundKeyEvent {
                source: InboundKeySource::HdmiCec,
                key: InboundKey::Navigation(NavigationKey::Ok),
                action: InboundKeyAction::Release,
                raw_code: 0x00,
            },
            InboundKeyEvent {
                source: InboundKeySource::HdmiCec,
                key: InboundKey::VolumeUp,
                action: InboundKeyAction::Press,
                raw_code: 0x41,
            },
            InboundKeyEvent {
                source: InboundKeySource::HdmiCec,
                key: InboundKey::VolumeUp,
                action: InboundKeyAction::Release,
                raw_code: 0x41,
            },
        ]
    );

    assert_eq!(parse_cec_log_line("unrecognized line", None), None);
}

#[test]
fn cec_log_lines_ignore_timestamps_and_decode_trailing_frames() {
    assert_eq!(
        parse_cec_log_line("12:34:56 TRAFFIC: [  1001] >> 04:44:01", None),
        Some(InboundKeyEvent {
            source: InboundKeySource::HdmiCec,
            key: InboundKey::Navigation(NavigationKey::Up),
            action: InboundKeyAction::Press,
            raw_code: 0x01,
        })
    );
    assert_eq!(
        parse_cec_log_line("12:44:01 NOTICE: [  3000] polling device 0", None),
        None
    );
}
