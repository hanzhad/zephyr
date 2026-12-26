use contracts::common::{DeviceId, KeyCode, PlaybackGen};
use contracts::kernel::{AudioSnapshot, CoreEvent, PlaybackPhase, PlaybackSnapshot, ToastKind};
use contracts::os::{AudioOutputKind, AudioRoute};
use kernel_eventbus::EventBus;
use kernel_ports::{EventPublisher, PortError};

fn toast(message: &str) -> CoreEvent {
    CoreEvent::Toast {
        kind: ToastKind::Info,
        message: message.to_string(),
    }
}

fn playback_state(state_rev: u64, phase: PlaybackPhase, position_sec: u64) -> CoreEvent {
    CoreEvent::PlaybackState {
        state_rev,
        snapshot: PlaybackSnapshot {
            phase,
            gen: PlaybackGen(state_rev),
            media_id: Some(format!("media-{state_rev}")),
            position_sec,
        },
    }
}

fn audio_state(state_rev: u64, volume_pct: u8, muted: bool) -> CoreEvent {
    CoreEvent::AudioState {
        state_rev,
        snapshot: AudioSnapshot {
            volume_pct,
            muted,
            active_route: AudioRoute {
                kind: AudioOutputKind::Hdmi,
                device_id: DeviceId("hdmi-0".to_string()),
                label: "HDMI".to_string(),
            },
            is_fallback: false,
        },
    }
}

fn publish_via_port(publisher: &dyn EventPublisher, event: CoreEvent) -> Result<(), PortError> {
    publisher.publish(event)
}

#[test]
fn publish_with_zero_subscribers_does_not_panic_and_succeeds() {
    let bus = EventBus::new();
    assert_eq!(bus.subscriber_count(), 0);

    assert!(bus.publish(toast("boot")).is_ok());
    assert!(bus.publish(CoreEvent::HardwareKey(KeyCode::Home)).is_ok());
    assert_eq!(bus.subscriber_count(), 0);
}

#[test]
fn single_subscriber_receives_events_in_fifo_order() {
    let bus = EventBus::new();
    let sub = bus.subscribe();
    assert_eq!(bus.subscriber_count(), 1);

    let events = vec![
        toast("started"),
        playback_state(1, PlaybackPhase::Playing, 12),
        audio_state(2, 65, false),
        CoreEvent::HardwareKey(KeyCode::PlayPause),
    ];

    for event in &events {
        assert_eq!(bus.publish(event.clone()), Ok(()));
    }

    for expected in events {
        assert_eq!(sub.try_recv(), Some(expected));
    }
    assert_eq!(sub.try_recv(), None);
}

#[test]
fn multiple_subscribers_receive_all_events_in_order() {
    let bus = EventBus::new();
    let sub_a = bus.subscribe();
    let sub_b = bus.subscribe();
    let sub_c = bus.subscribe();
    assert_eq!(bus.subscriber_count(), 3);

    let events = vec![
        toast("one"),
        toast("two"),
        playback_state(3, PlaybackPhase::Paused, 42),
        audio_state(4, 30, true),
        CoreEvent::HardwareKey(KeyCode::Mute),
    ];

    for event in &events {
        assert_eq!(bus.publish(event.clone()), Ok(()));
    }

    for sub in [&sub_a, &sub_b, &sub_c] {
        for expected in &events {
            assert_eq!(sub.try_recv(), Some(expected.clone()));
        }
        assert_eq!(sub.try_recv(), None);
    }
}

#[test]
fn subscriber_only_receives_events_published_after_subscribing() {
    let bus = EventBus::new();
    let early = bus.subscribe();

    let first = toast("before-late");
    assert_eq!(bus.publish(first.clone()), Ok(()));

    let late = bus.subscribe();
    let second = toast("after-late");
    assert_eq!(bus.publish(second.clone()), Ok(()));

    assert_eq!(early.try_recv(), Some(first));
    assert_eq!(early.try_recv(), Some(second.clone()));
    assert_eq!(early.try_recv(), None);

    assert_eq!(late.try_recv(), Some(second));
    assert_eq!(late.try_recv(), None);
}

#[test]
fn dropping_subscriber_unsubscribes_cleanly_without_affecting_others() {
    let bus = EventBus::new();
    let sub_a = bus.subscribe();
    let sub_b = bus.subscribe();
    assert_eq!(bus.subscriber_count(), 2);

    drop(sub_a);
    assert_eq!(bus.subscriber_count(), 1);

    let e1 = toast("after-drop-1");
    let e2 = CoreEvent::HardwareKey(KeyCode::Select);
    assert_eq!(bus.publish(e1.clone()), Ok(()));
    assert_eq!(bus.publish(e2.clone()), Ok(()));

    assert_eq!(sub_b.try_recv(), Some(e1));
    assert_eq!(sub_b.try_recv(), Some(e2));
    assert_eq!(sub_b.try_recv(), None);

    drop(sub_b);
    assert_eq!(bus.subscriber_count(), 0);
    assert_eq!(bus.publish(toast("no-subscribers-left")), Ok(()));
}

#[test]
fn bounded_bus_is_drop_safe_and_never_panics_when_subscriber_is_slow() {
    let bus = EventBus::with_capacity(2);
    let sub = bus.subscribe();

    let published = vec![
        toast("e1"),
        toast("e2"),
        toast("e3"),
        toast("e4"),
        toast("e5"),
    ];

    for event in &published {
        let _ = bus.publish(event.clone());
    }

    let mut received = Vec::new();
    while let Some(event) = sub.try_recv() {
        received.push(event);
    }

    assert!(received.len() <= 2);
    for event in &received {
        assert!(published.contains(event));
    }
    assert_eq!(received, vec![toast("e4"), toast("e5")]);
}

#[test]
fn implements_kernel_ports_event_publisher() {
    let bus = EventBus::new();
    let sub = bus.subscribe();

    let event = toast("via-port");
    assert_eq!(publish_via_port(&bus, event.clone()), Ok(()));
    assert_eq!(sub.try_recv(), Some(event));
    assert_eq!(sub.try_recv(), None);
}
