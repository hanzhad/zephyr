use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use tvos_core::{CoreConfig, CoreRuntime};
use tvos_protocol::{
    ClientCommand, CommandErrorCode, CoreEvent, OnboardingActionKind, OnboardingCredentials,
    OnboardingFlow, SourceApp,
};
use tvos_server::CoreBackend;

static SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "tvos_onboarding_sync_{prefix}_{}_{seq}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create temp dir");
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn deserializes_sign_out_and_redacts_credentials_debug() {
    let sign_out_json = r#"{
        "type": "ONBOARDING_ACTION",
        "txId": 41,
        "service": "sweettv",
        "flow": "signin",
        "action": "sign_out"
    }"#;
    let cmd: ClientCommand = serde_json::from_str(sign_out_json).expect("parse sign_out");
    match cmd {
        ClientCommand::OnboardingAction {
            tx_id,
            service,
            flow,
            action,
            credentials,
            ..
        } => {
            assert_eq!(tx_id, 41);
            assert_eq!(service, SourceApp::Sweettv);
            assert_eq!(flow, OnboardingFlow::Signin);
            assert_eq!(action, OnboardingActionKind::SignOut);
            assert!(credentials.is_none());
        }
        other => panic!("unexpected command: {other:?}"),
    }

    let creds_json = r#"{
        "type": "ONBOARDING_ACTION",
        "txId": 42,
        "service": "youtube",
        "flow": "keys",
        "action": "keys_validated",
        "credentials": {
            "apiKey": "demo-yt-key-001",
            "clientId": "demo-client-id-001",
            "clientSecret": "demo-client-secret-001"
        }
    }"#;
    let cmd2: ClientCommand = serde_json::from_str(creds_json).expect("parse credentials");
    match cmd2 {
        ClientCommand::OnboardingAction {
            tx_id,
            action,
            credentials,
            ..
        } => {
            assert_eq!(tx_id, 42);
            assert_eq!(action, OnboardingActionKind::KeysValidated);
            let creds = credentials.expect("credentials present");
            assert_eq!(
                creds,
                OnboardingCredentials {
                    api_key: "demo-yt-key-001".to_owned(),
                    client_id: "demo-client-id-001".to_owned(),
                    client_secret: "demo-client-secret-001".to_owned(),
                }
            );
            let dbg = format!("{creds:?}");
            assert!(!dbg.contains("demo-yt-key-001"));
            assert!(!dbg.contains("demo-client-id-001"));
            assert!(!dbg.contains("demo-client-secret-001"));
            assert!(dbg.contains("REDACTED"));
        }
        other => panic!("unexpected command: {other:?}"),
    }
}

#[tokio::test]
async fn runtime_handles_keys_validated_credentials_and_sign_out() {
    let tmp = TempDir::new("rt");
    let runtime = CoreRuntime::new_with_clients(
        CoreConfig {
            headless: true,
            data_dir: Some(tmp.0.clone()),
            ram_cap_mb: 45,
            ..Default::default()
        },
        None,
        None,
    )
    .await
    .expect("boot CoreRuntime");

    let mut rx = runtime.subscribe_events();

    // 1. Empty credentials must be rejected with InvalidCommand
    let bad_cmd: ClientCommand = serde_json::from_str(
        r#"{
            "type": "ONBOARDING_ACTION",
            "txId": 50,
            "service": "youtube",
            "flow": "keys",
            "action": "keys_validated",
            "credentials": { "apiKey": "  ", "clientId": "cid", "clientSecret": "sec" }
        }"#,
    )
    .expect("parse bad credentials");
    let bad_res = runtime.handle_command(bad_cmd).await;
    assert!(matches!(
        bad_res.as_slice(),
        [CoreEvent::CommandError {
            tx_id: 50,
            code: CommandErrorCode::InvalidCommand,
            ..
        }]
    ));

    // 2. Valid credentials configure yt_keys_configured = true and emit SystemState
    let ok_cmd: ClientCommand = serde_json::from_str(
        r#"{
            "type": "ONBOARDING_ACTION",
            "txId": 51,
            "service": "youtube",
            "flow": "keys",
            "action": "keys_validated",
            "credentials": {
                "apiKey": "demo-yt-key-002",
                "clientId": "demo-client-id-002",
                "clientSecret": "demo-client-secret-002"
            }
        }"#,
    )
    .expect("parse valid credentials");
    let ok_res = runtime.handle_command(ok_cmd).await;
    assert!(ok_res.is_empty(), "expected acked command, got {ok_res:?}");

    let mut saw_yt_keys = false;
    while let Ok(ev) = rx.try_recv() {
        if let CoreEvent::SystemState { system } = ev
            && system.yt_keys_configured
        {
            saw_yt_keys = true;
        }
    }
    assert!(saw_yt_keys, "expected SystemState with yt_keys_configured=true");

    // 3. Sign out SweetTV emits SystemState with sweettv_signed_in = false
    let sign_out_sweet: ClientCommand = serde_json::from_str(
        r#"{
            "type": "ONBOARDING_ACTION",
            "txId": 52,
            "service": "sweettv",
            "flow": "signin",
            "action": "sign_out"
        }"#,
    )
    .expect("parse sweettv sign_out");
    let res_sweet = runtime.handle_command(sign_out_sweet).await;
    assert!(res_sweet.is_empty());

    let mut saw_sweet_out = false;
    while let Ok(ev) = rx.try_recv() {
        if let CoreEvent::SystemState { system } = ev
            && !system.sweettv_signed_in
        {
            saw_sweet_out = true;
        }
    }
    assert!(saw_sweet_out, "expected SystemState with sweettv_signed_in=false");

    // 4. Sign out YouTube emits SystemState with yt_signed_in = false
    let sign_out_yt: ClientCommand = serde_json::from_str(
        r#"{
            "type": "ONBOARDING_ACTION",
            "txId": 53,
            "service": "youtube",
            "flow": "signin",
            "action": "sign_out"
        }"#,
    )
    .expect("parse youtube sign_out");
    let res_yt = runtime.handle_command(sign_out_yt).await;
    assert!(res_yt.is_empty());

    let mut saw_yt_out = false;
    while let Ok(ev) = rx.try_recv() {
        if let CoreEvent::SystemState { system } = ev
            && !system.yt_signed_in
        {
            saw_yt_out = true;
        }
    }
    assert!(saw_yt_out, "expected SystemState with yt_signed_in=false");
}

#[tokio::test]
async fn runtime_sign_out_clears_active_onboarding_doc_and_emits_onboarding_state() {
    let tmp = TempDir::new("signout_doc");
    let runtime = CoreRuntime::new_with_clients(
        CoreConfig {
            headless: true,
            data_dir: Some(tmp.0.clone()),
            ram_cap_mb: 45,
            ..Default::default()
        },
        None,
        None,
    )
    .await
    .expect("boot CoreRuntime");

    let mut rx = runtime.subscribe_events();

    let start_cmd: ClientCommand = serde_json::from_str(
        r#"{
            "type": "ONBOARDING_ACTION",
            "txId": 60,
            "service": "sweettv",
            "flow": "signin",
            "action": "start"
        }"#,
    )
    .expect("parse sweettv start");
    let start_res = runtime.handle_command(start_cmd).await;
    assert!(start_res.is_empty(), "expected acked start, got {start_res:?}");

    let mut saw_started_doc = false;
    while let Ok(ev) = rx.try_recv() {
        if let CoreEvent::OnboardingState { docs } = ev
            && docs
                .iter()
                .any(|d| d.service == SourceApp::Sweettv && d.flow == OnboardingFlow::Signin)
        {
            saw_started_doc = true;
        }
    }
    assert!(
        saw_started_doc,
        "expected OnboardingState with sweettv/signin doc after start"
    );

    let sign_out_cmd: ClientCommand = serde_json::from_str(
        r#"{
            "type": "ONBOARDING_ACTION",
            "txId": 61,
            "service": "sweettv",
            "flow": "signin",
            "action": "sign_out"
        }"#,
    )
    .expect("parse sweettv sign_out");
    let sign_out_res = runtime.handle_command(sign_out_cmd).await;
    assert!(
        sign_out_res.is_empty(),
        "expected acked sign_out, got {sign_out_res:?}"
    );

    let mut saw_cleared_onboarding_state = false;
    let mut saw_system_signed_out = false;
    while let Ok(ev) = rx.try_recv() {
        match ev {
            CoreEvent::OnboardingState { docs } => {
                assert!(
                    !docs.iter().any(|d| {
                        d.service == SourceApp::Sweettv && d.flow == OnboardingFlow::Signin
                    }),
                    "expected sweettv/signin doc removed after sign_out, got {docs:?}"
                );
                saw_cleared_onboarding_state = true;
            }
            CoreEvent::SystemState { system } if !system.sweettv_signed_in => {
                saw_system_signed_out = true;
            }
            _ => {}
        }
    }
    assert!(
        saw_cleared_onboarding_state,
        "expected CoreEvent::OnboardingState emitted on sign_out"
    );
    assert!(
        saw_system_signed_out,
        "expected CoreEvent::SystemState with sweettv_signed_in=false on sign_out"
    );
}
