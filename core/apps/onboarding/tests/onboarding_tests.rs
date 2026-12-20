use serde_json::json;
use tvos_app_onboarding::{
    KEY_WIZARD_TTL_MS, OnboardingActionInput, OnboardingService, SWEETTV_SIGNIN_TTL_MS,
    ServiceError, YOUTUBE_SIGNIN_TTL_MS, is_google_api_key_valid, is_google_client_id_valid,
    is_google_client_secret_valid, onboarding_file_path, read_onboarding_doc,
    validate_youtube_key_inputs, write_onboarding_doc_atomic,
};
use tvos_protocol::{
    CoreEvent, ItemState, OnboardingActionKind, OnboardingDoc, OnboardingFlow, OnboardingState,
    SourceApp, YtKeyChecks,
};

#[test]
fn onboarding_ttls_0_based_step_key_wizard_atomic_io_and_secret_refused() {
    let tmp = std::env::temp_dir().join(format!(
        "tvos_onboarding_test_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp);

    let svc = OnboardingService::new(Some(tmp.clone()));
    let now_ms = 1_700_000_000_000i64;

    // 1. YouTube sign-in (10 min TTL, 0-based step)
    let yt_ev = svc
        .handle_action(
            OnboardingActionInput {
                service: SourceApp::Youtube,
                flow: OnboardingFlow::Signin,
                action: OnboardingActionKind::Start,
                step: None,
                tick_id: None,
                checks: None,
            },
            now_ms,
        )
        .unwrap();
    let CoreEvent::OnboardingState { docs } = yt_ev else {
        panic!("expected OnboardingState");
    };
    assert_eq!(docs.len(), 1);
    let yt_doc = &docs[0];
    assert_eq!(yt_doc.step, 0);
    assert_eq!(yt_doc.steps.len(), 3);
    assert_eq!(yt_doc.expires_ms, now_ms + YOUTUBE_SIGNIN_TTL_MS);
    assert!(yt_doc
        .link
        .as_deref()
        .unwrap()
        .starts_with("https://www.youtube.com/activate?user_code="));

    // Read atomically from disk
    let on_disk = read_onboarding_doc(&tmp, SourceApp::Youtube, now_ms + 1000)
        .unwrap()
        .expect("youtube.json readable");
    assert_eq!(on_disk.step, 0);
    // Expired after 10 min
    assert!(
        read_onboarding_doc(&tmp, SourceApp::Youtube, now_ms + YOUTUBE_SIGNIN_TTL_MS)
            .unwrap()
            .is_none()
    );

    // 2. SWEET.TV partner sign-in (6 hr TTL)
    let sw_ev = svc
        .handle_action(
            OnboardingActionInput {
                service: SourceApp::Sweettv,
                flow: OnboardingFlow::Signin,
                action: OnboardingActionKind::Start,
                step: None,
                tick_id: None,
                checks: None,
            },
            now_ms,
        )
        .unwrap();
    let CoreEvent::OnboardingState { docs: sw_docs } = sw_ev else {
        panic!("expected OnboardingState");
    };
    let sw_doc = sw_docs
        .iter()
        .find(|d| d.service == SourceApp::Sweettv)
        .unwrap();
    assert_eq!(sw_doc.step, 0);
    assert_eq!(sw_doc.expires_ms, now_ms + SWEETTV_SIGNIN_TTL_MS);
    assert!(sw_doc
        .link
        .as_deref()
        .unwrap()
        .starts_with("https://sweet.tv/addDevice?connectCode="));

    // Renew code
    let renew_ev = svc
        .handle_action(
            OnboardingActionInput {
                service: SourceApp::Sweettv,
                flow: OnboardingFlow::Signin,
                action: OnboardingActionKind::Renew,
                step: None,
                tick_id: None,
                checks: None,
            },
            now_ms + 5000,
        )
        .unwrap();
    let CoreEvent::OnboardingState { docs: ren_docs } = renew_ev else {
        panic!("expected OnboardingState");
    };
    let ren_sw = ren_docs
        .iter()
        .find(|d| d.service == SourceApp::Sweettv)
        .unwrap();
    assert_ne!(ren_sw.code, sw_doc.code);
    assert_eq!(ren_sw.expires_ms, now_ms + 5000 + SWEETTV_SIGNIN_TTL_MS);

    // StepNext advances 0 -> 1 -> 2 -> Done
    let _ = svc
        .handle_action(
            OnboardingActionInput {
                service: SourceApp::Sweettv,
                flow: OnboardingFlow::Signin,
                action: OnboardingActionKind::StepNext,
                step: None,
                tick_id: None,
                checks: None,
            },
            now_ms + 6000,
        )
        .unwrap();
    let s2 = svc
        .handle_action(
            OnboardingActionInput {
                service: SourceApp::Sweettv,
                flow: OnboardingFlow::Signin,
                action: OnboardingActionKind::StepNext,
                step: None,
                tick_id: None,
                checks: None,
            },
            now_ms + 7000,
        )
        .unwrap();
    if let CoreEvent::OnboardingState { docs } = s2 {
        let d = docs.iter().find(|d| d.service == SourceApp::Sweettv).unwrap();
        assert_eq!(d.step, 2);
        assert_eq!(d.state, OnboardingState::Active);
    }
    let done = svc
        .handle_action(
            OnboardingActionInput {
                service: SourceApp::Sweettv,
                flow: OnboardingFlow::Signin,
                action: OnboardingActionKind::StepNext,
                step: None,
                tick_id: None,
                checks: None,
            },
            now_ms + 8000,
        )
        .unwrap();
    if let CoreEvent::OnboardingState { docs } = done {
        let d = docs.iter().find(|d| d.service == SourceApp::Sweettv).unwrap();
        assert_eq!(d.state, OnboardingState::Done);
        assert_eq!(d.step, 2);
    }

    // 3. YouTube 4-step Key Wizard + local format validators + boolean keys_validated
    assert!(is_google_api_key_valid(concat!("AIza", "SyDaGmWKa4JsXZ-HjGw7ISLn_3namR12345")));
    assert!(!is_google_api_key_valid("short"));
    assert!(is_google_client_id_valid(
        "1234567890-abcdef123.apps.googleusercontent.com"
    ));
    assert!(!is_google_client_id_valid("bad.example.com"));
    assert!(is_google_client_secret_valid("GOCSPX-abcdef123456"));
    assert!(!is_google_client_secret_valid("not-a-secret"));

    let checks = validate_youtube_key_inputs(
        concat!("AIza", "SyDaGmWKa4JsXZ-HjGw7ISLn_3namR12345"),
        "1234567890-abcdef123.apps.googleusercontent.com",
        "GOCSPX-abcdef123456",
    )
    .unwrap();
    assert_eq!(
        checks,
        YtKeyChecks {
            key: true,
            client_id: true,
            secret: true
        }
    );

    let kw_start = svc
        .handle_action(
            OnboardingActionInput {
                service: SourceApp::Youtube,
                flow: OnboardingFlow::Keys,
                action: OnboardingActionKind::Start,
                step: None,
                tick_id: None,
                checks: None,
            },
            now_ms,
        )
        .unwrap();
    if let CoreEvent::OnboardingState { docs } = kw_start {
        let d = docs.iter().find(|d| d.service == SourceApp::Youtube).unwrap();
        assert_eq!(d.steps.len(), 4);
        assert_eq!(d.step, 0);
        assert_eq!(d.expires_ms, now_ms + KEY_WIZARD_TTL_MS);
    }

    let kw_tick = svc
        .handle_action(
            OnboardingActionInput {
                service: SourceApp::Youtube,
                flow: OnboardingFlow::Keys,
                action: OnboardingActionKind::TickToggle,
                step: None,
                tick_id: Some("key".to_owned()),
                checks: None,
            },
            now_ms + 1000,
        )
        .unwrap();
    if let CoreEvent::OnboardingState { docs } = kw_tick {
        let d = docs.iter().find(|d| d.service == SourceApp::Youtube).unwrap();
        let items = d.items.as_ref().unwrap();
        assert_eq!(items[0].s, ItemState::Ok);
        assert_eq!(items[1].s, ItemState::Wait);
    }

    let kw_done = svc
        .handle_action(
            OnboardingActionInput {
                service: SourceApp::Youtube,
                flow: OnboardingFlow::Keys,
                action: OnboardingActionKind::KeysValidated,
                step: None,
                tick_id: None,
                checks: Some(checks),
            },
            now_ms + 2000,
        )
        .unwrap();
    if let CoreEvent::OnboardingState { docs } = kw_done {
        let d = docs.iter().find(|d| d.service == SourceApp::Youtube).unwrap();
        assert_eq!(d.state, OnboardingState::Done);
        assert_eq!(d.step, 3);
    }
    assert!(svc.yt_keys_configured());

    // 4. SecretRefused when raw AIza or GOCSPX strings are injected into OnboardingDoc
    let mut bad_doc: OnboardingDoc = on_disk.clone();
    bad_doc.title.tv = concat!("Key is AIza", "SyDaGmWKa4JsXZ-HjGw7ISLn_3namR12345").to_owned();
    let err1 = svc.publish_doc(bad_doc.clone()).unwrap_err();
    assert!(matches!(err1, ServiceError::SecretRefused(_)));

    let mut bad_doc2 = on_disk.clone();
    bad_doc2.code = Some("GOCSPX-abcdef123456".to_owned());
    let err2 = write_onboarding_doc_atomic(&tmp, &bad_doc2).unwrap_err();
    assert!(matches!(err2, ServiceError::SecretRefused(_)));

    // Also verify read_onboarding_doc refuses poisoned file on disk
    let poisoned_path = onboarding_file_path(&tmp, SourceApp::Youtube);
    let mut raw_val = serde_json::to_value(&on_disk).unwrap();
    raw_val["hint"]["tv"] = json!("leaked GOCSPX-abcdef123456");
    std::fs::write(&poisoned_path, serde_json::to_string(&raw_val).unwrap()).unwrap();
    let read_err = read_onboarding_doc(&tmp, SourceApp::Youtube, now_ms + 500).unwrap_err();
    assert!(matches!(read_err, ServiceError::SecretRefused(_)));

    // 5. OnboardingService::new reloads unexpired docs on startup and discards expired/secret-bearing docs
    let reload_dir = std::env::temp_dir().join(format!(
        "tvos_onboarding_reload_test_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&reload_dir);
    let real_now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;

    let writer_svc = OnboardingService::new(Some(reload_dir.clone()));
    writer_svc
        .handle_action(
            OnboardingActionInput {
                service: SourceApp::Sweettv,
                flow: OnboardingFlow::Signin,
                action: OnboardingActionKind::Start,
                step: None,
                tick_id: None,
                checks: None,
            },
            real_now_ms,
        )
        .unwrap();
    // Write a secret-bearing youtube.json directly on disk
    let mut leaked_yt = on_disk.clone();
    leaked_yt.service = SourceApp::Youtube;
    leaked_yt.expires_ms = real_now_ms + YOUTUBE_SIGNIN_TTL_MS;
    let mut leaked_val = serde_json::to_value(&leaked_yt).unwrap();
    leaked_val["title"]["tv"] = json!(concat!("AIza", "SyDaGmWKa4JsXZ-HjGw7ISLn_3namR12345"));
    std::fs::write(
        onboarding_file_path(&reload_dir, SourceApp::Youtube),
        serde_json::to_string(&leaked_val).unwrap(),
    )
    .unwrap();

    let reloaded = OnboardingService::new(Some(reload_dir.clone()));
    let active = reloaded.active_docs(real_now_ms);
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].service, SourceApp::Sweettv);

    // Expired sweettv.json is discarded on startup
    let mut expired_sw = active[0].clone();
    expired_sw.expires_ms = real_now_ms - 1_000;
    write_onboarding_doc_atomic(&reload_dir, &expired_sw).unwrap();
    let reloaded_expired = OnboardingService::new(Some(reload_dir.clone()));
    assert!(reloaded_expired.active_docs(real_now_ms).is_empty());

    let _ = std::fs::remove_dir_all(&reload_dir);
    let _ = std::fs::remove_dir_all(&tmp);
}
