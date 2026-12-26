//! Acceptance tests for the in-memory `MemUserState` implementation of `UserStatePort`.

use contracts::common::DeviceId;
use contracts::data::{UserStatePort, WatchProgress};
use ct_kernel_data::verify_user_state_progress_and_audio_pref;
use userstate::MemUserState;

#[test]
fn mem_user_state_passes_kernel_data_contract() {
    let state = MemUserState::new();
    verify_user_state_progress_and_audio_pref(&state);
}

#[test]
fn watch_progress_overwrites_cleanly_and_isolates_media_ids() {
    let state = MemUserState::new();

    assert_eq!(
        state
            .get_watch_progress("movie-a")
            .expect("missing media_id lookup must succeed"),
        None
    );

    let first_a = WatchProgress {
        media_id: "movie-a".to_owned(),
        position_sec: 45,
        duration_sec: Some(1_800),
        updated_at_epoch_sec: 1_700_000_001,
    };
    let item_b = WatchProgress {
        media_id: "movie-b".to_owned(),
        position_sec: 300,
        duration_sec: Some(5_400),
        updated_at_epoch_sec: 1_700_000_002,
    };

    state
        .upsert_watch_progress(first_a.clone(), false)
        .expect("initial upsert with flush=false must succeed");
    state
        .upsert_watch_progress(item_b.clone(), true)
        .expect("upsert for second media_id must succeed");

    assert_eq!(
        state
            .get_watch_progress("movie-a")
            .expect("lookup after flush=false upsert must succeed"),
        Some(first_a)
    );

    let overwritten_a = WatchProgress {
        media_id: "movie-a".to_owned(),
        position_sec: 1_200,
        duration_sec: None,
        updated_at_epoch_sec: 1_700_000_500,
    };
    state
        .upsert_watch_progress(overwritten_a.clone(), true)
        .expect("overwrite upsert must succeed");

    assert_eq!(
        state
            .get_watch_progress("movie-a")
            .expect("lookup after overwrite must succeed"),
        Some(overwritten_a)
    );
    assert_eq!(
        state
            .get_watch_progress("movie-b")
            .expect("other media_id must remain readable"),
        Some(item_b)
    );
}

#[test]
fn preferred_audio_device_defaults_none_persists_replaces_and_clears() {
    let state = MemUserState::new();

    assert_eq!(
        state
            .preferred_audio_device()
            .expect("initial preferred_audio_device must succeed"),
        None
    );

    let hdmi = DeviceId("hdmi:0".to_owned());
    state
        .set_preferred_audio_device(Some(hdmi.clone()))
        .expect("setting hdmi audio device must succeed");
    assert_eq!(
        state
            .preferred_audio_device()
            .expect("reading hdmi audio device must succeed"),
        Some(hdmi)
    );

    let bt = DeviceId("bt:aa:bb:cc:dd:ee:ff".to_owned());
    state
        .set_preferred_audio_device(Some(bt.clone()))
        .expect("replacing audio device must succeed");
    assert_eq!(
        state
            .preferred_audio_device()
            .expect("reading replaced audio device must succeed"),
        Some(bt)
    );

    state
        .set_preferred_audio_device(None)
        .expect("clearing audio device must succeed");
    assert_eq!(
        state
            .preferred_audio_device()
            .expect("reading cleared audio device must succeed"),
        None
    );
}
