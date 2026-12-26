//! Regression tests verifying `BtAudioOutput::write_frames` forwards scaled PCM
//! samples to `BluetoothPort::write_a2dp_frames`.

use std::sync::Arc;

use audio::AudioOutput;
use audio_bt::BtAudioOutput;
use contracts::common::DeviceId;
use hal_bluetooth::{BtDevice, FakeBluetoothAdapter};

const SPEAKER_ADDR: &str = "AA:BB:CC:DD:EE:01";

fn ready_adapter() -> Arc<FakeBluetoothAdapter> {
    Arc::new(FakeBluetoothAdapter::new(vec![BtDevice {
        address: SPEAKER_ADDR.to_owned(),
        name: "Living Room Speaker".to_owned(),
        paired: true,
        connected: true,
        is_a2dp_sink: true,
    }]))
}

#[test]
fn write_frames_submits_volume_scaled_muted_and_clamped_samples() {
    let input = [1_000_i16, -1_000];

    let adapter_75 = ready_adapter();
    let mut out_75 = BtAudioOutput::new(
        DeviceId(format!("bt:{SPEAKER_ADDR}")),
        SPEAKER_ADDR,
        Arc::clone(&adapter_75),
    );
    out_75.open().expect("open should succeed");
    out_75.set_volume(75).expect("set_volume(75) should succeed");
    assert_eq!(out_75.write_frames(&input).expect("write at vol 75"), 2);
    assert_eq!(adapter_75.recorded_frames(), vec![750, -750]);

    let adapter_muted = ready_adapter();
    let mut out_muted = BtAudioOutput::new(
        DeviceId(format!("bt:{SPEAKER_ADDR}")),
        SPEAKER_ADDR,
        Arc::clone(&adapter_muted),
    );
    out_muted.open().expect("open should succeed");
    out_muted
        .set_volume(75)
        .expect("set_volume(75) should succeed");
    out_muted
        .set_muted(true)
        .expect("set_muted(true) should succeed");
    assert_eq!(
        out_muted.write_frames(&input).expect("write while muted"),
        2
    );
    assert_eq!(adapter_muted.recorded_frames(), vec![0, 0]);

    let adapter_150 = ready_adapter();
    let mut out_150 = BtAudioOutput::new(
        DeviceId(format!("bt:{SPEAKER_ADDR}")),
        SPEAKER_ADDR,
        Arc::clone(&adapter_150),
    );
    out_150.open().expect("open should succeed");
    out_150
        .set_volume(150)
        .expect("set_volume(150) should clamp to 100");
    assert_eq!(out_150.write_frames(&input).expect("write at vol 150"), 2);
    assert_eq!(adapter_150.recorded_frames(), vec![1_000, -1_000]);
}
