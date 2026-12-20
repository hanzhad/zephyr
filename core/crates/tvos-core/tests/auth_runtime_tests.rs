use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use tvos_app_onboarding::YouTubeApiCredentials;
use tvos_core::{CoreConfig, CoreRuntime};
use tvos_protocol::{
    ClientCommand, OnboardingActionKind, OnboardingCredentials, OnboardingFlow, SourceApp,
};
use tvos_server::CoreBackend;
use tvos_store::ServiceTokens;

static TEST_SEQ: AtomicU64 = AtomicU64::new(1);

fn unique_test_dir(tag: &str) -> PathBuf {
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "zephyr_auth_runtime_{tag}_{}_{seq}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    dir
}

#[tokio::test]
async fn non_headless_runtime_derives_auth_from_token_store_and_restores_on_restart() {
    let dir = unique_test_dir("restart");

    // 1. First boot (non-headless, empty data_dir): nothing signed in
    let rt1 = CoreRuntime::new(CoreConfig {
        headless: false,
        data_dir: Some(dir.clone()),
        ..CoreConfig::default()
    })
    .await
    .expect("boot rt1");

    let s0 = rt1.system_state();
    assert!(!s0.sweettv_signed_in, "sweettv must not be hardcoded true");
    assert!(!s0.yt_signed_in, "youtube must not be hardcoded true");
    assert!(!s0.yt_keys_configured, "yt keys must not be hardcoded true");

    // 2. Save SWEET.TV tokens, YouTube credentials, and YouTube tokens
    rt1.save_service_tokens(
        SourceApp::Sweettv,
        ServiceTokens {
            access_token: "sw_rt_access".to_owned(),
            refresh_token: "sw_rt_refresh".to_owned(),
            expires_at_ms: 1_900_000_000_000,
        },
    )
    .expect("save sweettv");

    rt1.save_youtube_credentials(YouTubeApiCredentials {
        api_key: concat!("AIza", "TestKey0004").to_owned(),
        client_id: "123456789-rtclient.apps.googleusercontent.com".to_owned(),
        client_secret: concat!("GOCSPX-", "testsec004").to_owned(),
    })
    .expect("save yt creds");

    rt1.save_service_tokens(
        SourceApp::Youtube,
        ServiceTokens {
            access_token: "yt_rt_access".to_owned(),
            refresh_token: "yt_rt_refresh".to_owned(),
            expires_at_ms: 1_900_000_000_000,
        },
    )
    .expect("save yt tokens");

    let s1 = rt1.system_state();
    assert!(s1.sweettv_signed_in);
    assert!(s1.yt_keys_configured);
    assert!(s1.yt_signed_in);

    let tokens_path = dir.join("tokens.json");
    assert!(tokens_path.exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&tokens_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    rt1.shutdown().await;

    // 3. Restart runtime: auth status restored from TokenStore
    let rt2 = CoreRuntime::new(CoreConfig {
        headless: false,
        data_dir: Some(dir.clone()),
        ..CoreConfig::default()
    })
    .await
    .expect("boot rt2");

    let s2 = rt2.system_state();
    assert!(s2.sweettv_signed_in, "sweettv restored after restart");
    assert!(s2.yt_keys_configured, "yt keys restored after restart");
    assert!(s2.yt_signed_in, "yt signed_in restored after restart");

    // 4. Sign out both services -> updates state and deletes tokens
    rt2.sign_out(SourceApp::Sweettv).expect("sign out sweettv");
    assert!(!rt2.system_state().sweettv_signed_in);
    assert!(rt2.system_state().yt_signed_in);

    rt2.sign_out(SourceApp::Youtube).expect("sign out youtube");
    assert!(!rt2.system_state().yt_signed_in);

    rt2.shutdown().await;

    // 5. Restart again -> both remain signed out
    let rt3 = CoreRuntime::new(CoreConfig {
        headless: false,
        data_dir: Some(dir.clone()),
        ..CoreConfig::default()
    })
    .await
    .expect("boot rt3");

    let s3 = rt3.system_state();
    assert!(!s3.sweettv_signed_in);
    assert!(!s3.yt_signed_in);
    assert!(s3.yt_keys_configured);

    rt3.shutdown().await;
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn onboarding_action_commands_persist_auth_across_non_headless_restart() {
    let dir = unique_test_dir("cmd_restart");

    let rt1 = CoreRuntime::new(CoreConfig {
        headless: false,
        data_dir: Some(dir.clone()),
        ..CoreConfig::default()
    })
    .await
    .expect("boot rt1");

    let s0 = rt1.system_state();
    assert!(!s0.sweettv_signed_in);
    assert!(!s0.yt_signed_in);
    assert!(!s0.yt_keys_configured);

    // 1. Validate and persist YouTube credentials via OnboardingAction
    let res = rt1
        .handle_command(ClientCommand::OnboardingAction {
            tx_id: 101,
            service: SourceApp::Youtube,
            flow: OnboardingFlow::Keys,
            action: OnboardingActionKind::KeysValidated,
            step: None,
            tick_id: None,
            checks: None,
            credentials: Some(OnboardingCredentials {
                api_key: concat!("AIza", "CmdKey0001").to_owned(),
                client_id: "123456789-cmdclient.apps.googleusercontent.com".to_owned(),
                client_secret: concat!("GOCSPX-", "cmdsec001").to_owned(),
            }),
        })
        .await;
    assert!(res.is_empty(), "expected acked keys_validated, got {res:?}");
    assert!(rt1.system_state().yt_keys_configured);

    // 2. Start and complete SWEET.TV sign-in via OnboardingAction
    let res = rt1
        .handle_command(ClientCommand::OnboardingAction {
            tx_id: 102,
            service: SourceApp::Sweettv,
            flow: OnboardingFlow::Signin,
            action: OnboardingActionKind::Start,
            step: None,
            tick_id: None,
            checks: None,
            credentials: None,
        })
        .await;
    assert!(res.is_empty(), "expected acked sweettv start, got {res:?}");

    let res = rt1
        .handle_command(ClientCommand::OnboardingAction {
            tx_id: 103,
            service: SourceApp::Sweettv,
            flow: OnboardingFlow::Signin,
            action: OnboardingActionKind::StepNext,
            step: Some(3),
            tick_id: None,
            checks: None,
            credentials: None,
        })
        .await;
    assert!(res.is_empty(), "expected acked sweettv done, got {res:?}");
    assert!(rt1.system_state().sweettv_signed_in);

    // 3. Start and complete YouTube sign-in via OnboardingAction
    let res = rt1
        .handle_command(ClientCommand::OnboardingAction {
            tx_id: 104,
            service: SourceApp::Youtube,
            flow: OnboardingFlow::Signin,
            action: OnboardingActionKind::Start,
            step: None,
            tick_id: None,
            checks: None,
            credentials: None,
        })
        .await;
    assert!(res.is_empty(), "expected acked yt start, got {res:?}");

    let res = rt1
        .handle_command(ClientCommand::OnboardingAction {
            tx_id: 105,
            service: SourceApp::Youtube,
            flow: OnboardingFlow::Signin,
            action: OnboardingActionKind::StepNext,
            step: Some(3),
            tick_id: None,
            checks: None,
            credentials: None,
        })
        .await;
    assert!(res.is_empty(), "expected acked yt done, got {res:?}");
    assert!(rt1.system_state().yt_signed_in);

    rt1.shutdown().await;

    // 4. Restart in non-headless mode on the same dir -> all flags persisted
    let rt2 = CoreRuntime::new(CoreConfig {
        headless: false,
        data_dir: Some(dir.clone()),
        ..CoreConfig::default()
    })
    .await
    .expect("boot rt2");

    let s2 = rt2.system_state();
    assert!(s2.sweettv_signed_in, "sweettv_signed_in must survive restart");
    assert!(s2.yt_signed_in, "yt_signed_in must survive restart");
    assert!(s2.yt_keys_configured, "yt_keys_configured must survive restart");

    // 5. Sign out both services via OnboardingAction and verify persistence
    for (tx_id, service) in [(106, SourceApp::Sweettv), (107, SourceApp::Youtube)] {
        let res = rt2
            .handle_command(ClientCommand::OnboardingAction {
                tx_id,
                service,
                flow: OnboardingFlow::Signin,
                action: OnboardingActionKind::SignOut,
                step: None,
                tick_id: None,
                checks: None,
                credentials: None,
            })
            .await;
        assert!(res.is_empty(), "expected acked sign_out, got {res:?}");
    }
    assert!(!rt2.system_state().sweettv_signed_in);
    assert!(!rt2.system_state().yt_signed_in);

    rt2.shutdown().await;

    let rt3 = CoreRuntime::new(CoreConfig {
        headless: false,
        data_dir: Some(dir.clone()),
        ..CoreConfig::default()
    })
    .await
    .expect("boot rt3");

    let s3 = rt3.system_state();
    assert!(!s3.sweettv_signed_in);
    assert!(!s3.yt_signed_in);
    assert!(s3.yt_keys_configured);

    rt3.shutdown().await;
    let _ = fs::remove_dir_all(&dir);
}
