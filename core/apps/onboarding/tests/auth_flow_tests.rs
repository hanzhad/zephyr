use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use tvos_app_onboarding::{
    AuthCredentialSink, AuthTokenPair, FixtureSweetTvAuthClient, FixtureYouTubeAuthClient,
    OnboardingService, PollResult, ServiceError, YouTubeApiCredentials, onboarding_file_path,
};
use tvos_protocol::{CoreEvent, OnboardingState, SourceApp, guard_no_secrets};

static TEST_SEQ: AtomicU64 = AtomicU64::new(1);

fn unique_test_dir(tag: &str) -> PathBuf {
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "zephyr_onboarding_auth_{tag}_{}_{seq}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    dir
}

#[derive(Default)]
struct MemoryCredentialSink {
    sweettv: Mutex<Option<AuthTokenPair>>,
    youtube: Mutex<Option<AuthTokenPair>>,
    yt_creds: Mutex<Option<YouTubeApiCredentials>>,
}

impl AuthCredentialSink for MemoryCredentialSink {
    fn save_sweettv_tokens(&self, tokens: &AuthTokenPair, _now_ms: i64) -> Result<(), ServiceError> {
        *self.sweettv.lock().unwrap() = Some(tokens.clone());
        Ok(())
    }

    fn save_youtube_tokens(&self, tokens: &AuthTokenPair, _now_ms: i64) -> Result<(), ServiceError> {
        *self.youtube.lock().unwrap() = Some(tokens.clone());
        Ok(())
    }

    fn save_youtube_credentials(&self, creds: &YouTubeApiCredentials) -> Result<(), ServiceError> {
        *self.yt_creds.lock().unwrap() = Some(creds.clone());
        Ok(())
    }

    fn delete_service_tokens(&self, service: SourceApp) -> Result<(), ServiceError> {
        match service {
            SourceApp::Sweettv => *self.sweettv.lock().unwrap() = None,
            SourceApp::Youtube => *self.youtube.lock().unwrap() = None,
        }
        Ok(())
    }
}

#[test]
fn sweettv_device_code_poll_refresh_and_sign_out() {
    let dir = unique_test_dir("sweettv");
    let svc = OnboardingService::new(Some(dir.clone()));
    let sink = MemoryCredentialSink::default();
    let client = FixtureSweetTvAuthClient::default_fixture();
    let now_ms = 1_700_000_000_000i64;

    // 1. Start device-code flow
    let (start_doc, device_token) = svc
        .start_sweettv_signin(&client, now_ms)
        .expect("start sweettv signin");
    assert_eq!(start_doc.service, SourceApp::Sweettv);
    assert_eq!(start_doc.state, OnboardingState::Active);
    assert!(start_doc.code.as_deref().unwrap_or("").contains('-'));
    assert!(!device_token.is_empty());

    // 2. First poll -> Pending
    let poll1 = svc
        .poll_sweettv_signin(&client, &device_token, &sink, now_ms + 5_000)
        .expect("poll 1");
    assert!(matches!(poll1, PollResult::Pending));
    assert!(sink.sweettv.lock().unwrap().is_none());

    // 3. Second poll -> Authorized, persists tokens, OnboardingDoc has zero secrets
    let poll2 = svc
        .poll_sweettv_signin(&client, &device_token, &sink, now_ms + 10_000)
        .expect("poll 2");
    let PollResult::Authorized(done_doc) = poll2 else {
        panic!("expected Authorized");
    };
    assert_eq!(done_doc.state, OnboardingState::Done);
    let doc_val = serde_json::to_value(&done_doc).unwrap();
    guard_no_secrets(&doc_val, "done_doc").expect("no secrets in onboarding doc");

    let stored = sink.sweettv.lock().unwrap().clone().expect("tokens saved");
    assert!(!stored.access_token.is_empty());
    assert!(!stored.refresh_token.is_empty());

    // 4. Refresh token updates sink
    let refreshed = svc
        .refresh_sweettv_token(&client, &stored.refresh_token, &sink, now_ms + 60_000)
        .expect("refresh sweettv");
    assert_ne!(refreshed.access_token, stored.access_token);
    assert_eq!(
        sink.sweettv.lock().unwrap().as_ref().unwrap().access_token,
        refreshed.access_token
    );

    // 5. Sign out deletes stored tokens and onboarding state file
    let ev = svc
        .sign_out(SourceApp::Sweettv, &sink, now_ms + 70_000)
        .expect("sign out sweettv");
    assert!(matches!(ev, CoreEvent::OnboardingState { docs } if docs.is_empty()));
    assert!(sink.sweettv.lock().unwrap().is_none());
    assert!(!onboarding_file_path(&dir, SourceApp::Sweettv).exists());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn youtube_device_code_poll_refresh_credentials_and_sign_out() {
    let dir = unique_test_dir("youtube");
    let svc = OnboardingService::new(Some(dir.clone()));
    let sink = MemoryCredentialSink::default();
    let client = FixtureYouTubeAuthClient::default_fixture();
    let now_ms = 1_700_000_000_000i64;

    // 1. Invalid credentials rejected
    let bad_creds = YouTubeApiCredentials {
        api_key: "bad-key".to_owned(),
        client_id: "bad-id".to_owned(),
        client_secret: "bad-secret".to_owned(),
    };
    assert!(matches!(
        svc.save_youtube_credentials(&bad_creds, &sink, now_ms),
        Err(ServiceError::InvalidArgument(_))
    ));
    assert!(!svc.yt_keys_configured());

    // 2. Valid credentials persisted to sink, never written into OnboardingDoc
    let creds = YouTubeApiCredentials {
        api_key: concat!("AIza", "TestKey0002").to_owned(),
        client_id: "123456789-ytclient.apps.googleusercontent.com".to_owned(),
        client_secret: concat!("GOCSPX-", "testsec002").to_owned(),
    };
    let ev = svc
        .save_youtube_credentials(&creds, &sink, now_ms)
        .expect("save valid creds");
    assert!(svc.yt_keys_configured());
    assert!(sink.yt_creds.lock().unwrap().is_some());
    let CoreEvent::OnboardingState { docs } = ev else {
        panic!("expected OnboardingState");
    };
    assert_eq!(docs.len(), 1);
    assert_eq!(docs[0].state, OnboardingState::Done);
    let doc_json = serde_json::to_string(&docs[0]).unwrap();
    assert!(!doc_json.contains(&creds.api_key));
    assert!(!doc_json.contains(&creds.client_secret));

    // 3. Start YouTube device-code OAuth flow
    let (start_doc, dc) = svc
        .start_youtube_signin(&client, &creds.client_id, now_ms + 1_000)
        .expect("start yt signin");
    assert_eq!(start_doc.service, SourceApp::Youtube);
    assert_eq!(start_doc.code.as_deref(), Some(dc.user_code.as_str()));

    // 4. Poll: Pending -> SlowDown -> Authorized
    assert!(matches!(
        svc.poll_youtube_signin(&client, &creds, &dc.device_code, &sink, now_ms + 2_000)
            .expect("poll 1"),
        PollResult::Pending
    ));
    assert!(matches!(
        svc.poll_youtube_signin(&client, &creds, &dc.device_code, &sink, now_ms + 7_000)
            .expect("poll 2"),
        PollResult::SlowDown
    ));
    let PollResult::Authorized(done_doc) = svc
        .poll_youtube_signin(&client, &creds, &dc.device_code, &sink, now_ms + 15_000)
        .expect("poll 3")
    else {
        panic!("expected Authorized");
    };
    assert_eq!(done_doc.state, OnboardingState::Done);

    let yt_tok = sink.youtube.lock().unwrap().clone().expect("yt token saved");
    let refreshed = svc
        .refresh_youtube_token(&client, &creds, &yt_tok.refresh_token, &sink, now_ms + 90_000)
        .expect("refresh yt");
    assert_ne!(refreshed.access_token, yt_tok.access_token);

    // 5. Sign out deletes YouTube token
    svc.sign_out(SourceApp::Youtube, &sink, now_ms + 95_000)
        .expect("sign out yt");
    assert!(sink.youtube.lock().unwrap().is_none());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn auth_flow_expired_and_denied_transition_to_failed() {
    let dir = unique_test_dir("failed");
    let svc = OnboardingService::new(Some(dir.clone()));
    let sink = MemoryCredentialSink::default();
    let now_ms = 1_700_000_000_000i64;

    let sw_client = FixtureSweetTvAuthClient::with_polls(vec![PollResult::Expired]);
    let (_, dev_tok) = svc.start_sweettv_signin(&sw_client, now_ms).unwrap();
    let res = svc
        .poll_sweettv_signin(&sw_client, &dev_tok, &sink, now_ms + 5_000)
        .unwrap();
    assert!(matches!(res, PollResult::Expired));
    assert!(sink.sweettv.lock().unwrap().is_none());
    let docs = svc.active_docs(now_ms + 5_000);
    assert_eq!(docs[0].state, OnboardingState::Failed);

    let yt_client = FixtureYouTubeAuthClient::with_polls(vec![PollResult::Denied]);
    let creds = YouTubeApiCredentials {
        api_key: concat!("AIza", "TestKey0003").to_owned(),
        client_id: "123456789-ytdeny.apps.googleusercontent.com".to_owned(),
        client_secret: concat!("GOCSPX-", "testsec003").to_owned(),
    };
    let (_, dc) = svc
        .start_youtube_signin(&yt_client, &creds.client_id, now_ms + 6_000)
        .unwrap();
    let res2 = svc
        .poll_youtube_signin(&yt_client, &creds, &dc.device_code, &sink, now_ms + 7_000)
        .unwrap();
    assert!(matches!(res2, PollResult::Denied));
    assert!(sink.youtube.lock().unwrap().is_none());

    let _ = fs::remove_dir_all(&dir);
}
