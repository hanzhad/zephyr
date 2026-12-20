use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use tvos_app_onboarding::YouTubeApiCredentials;
use tvos_core::{CoreConfig, CoreRuntime};
use tvos_protocol::SourceApp;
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
