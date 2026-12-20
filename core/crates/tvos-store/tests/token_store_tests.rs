use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use tvos_store::{ApiCredentials, AuthTokens, ServiceTokens, TokenStore};

static TEST_SEQ: AtomicU64 = AtomicU64::new(1);

fn unique_test_dir(tag: &str) -> PathBuf {
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "zephyr_token_store_{tag}_{}_{seq}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    dir
}

#[test]
fn token_store_atomic_write_0600_mode_and_reload() {
    let dir = unique_test_dir("atomic_0600");
    let path = dir.join("tokens.json");
    let store = TokenStore::new(&path);

    let saved = store
        .save_tokens(
            "provider_a",
            ServiceTokens {
                access_token: "pa_access_initial".to_owned(),
                refresh_token: "pa_refresh_initial".to_owned(),
                expires_at_ms: 1_700_000_060_000,
            },
        )
        .expect("save provider_a tokens");
    assert!(saved.is_signed_in("provider_a"));
    assert!(!saved.is_signed_in("provider_b"));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&path).expect("metadata").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "token store file must have 0600 permissions");
    }

    // Verify no leftover temp files in directory
    let entries: Vec<String> = fs::read_dir(&dir)
        .expect("read_dir")
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(entries, vec!["tokens.json".to_owned()]);

    // Atomic overwrite with provider_b tokens and credentials
    let api_key = concat!("AIza", "TestKey0001").to_owned();
    let client_id = "123456789-testclient.apps.googleusercontent.com".to_owned();
    let client_secret = concat!("GOCSPX-", "testsec001").to_owned();

    store
        .save_credentials(
            "provider_b",
            ApiCredentials {
                api_key: api_key.clone(),
                client_id: client_id.clone(),
                client_secret: client_secret.clone(),
            },
        )
        .expect("save provider_b creds");
    store
        .save_tokens(
            "provider_b",
            ServiceTokens {
                access_token: "pb_access_v1".to_owned(),
                refresh_token: "pb_refresh_v1".to_owned(),
                expires_at_ms: 1_700_000_120_000,
            },
        )
        .expect("save provider_b tokens");

    // Reload from fresh store handle
    let reloaded = TokenStore::new(&path).load().expect("reload tokens");
    assert!(reloaded.is_signed_in("provider_a"));
    assert!(reloaded.is_signed_in("provider_b"));
    assert!(reloaded.has_credentials("provider_b"));
    assert_eq!(reloaded.tokens["provider_a"].access_token, "pa_access_initial");
    assert_eq!(reloaded.tokens["provider_b"].refresh_token, "pb_refresh_v1");
    assert_eq!(reloaded.credentials["provider_b"].api_key, api_key);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&path).expect("metadata").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "overwritten token store must remain 0600");
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn token_store_tolerates_missing_and_corrupt_files() {
    let dir = unique_test_dir("corrupt");
    let path = dir.join("tokens.json");
    let store = TokenStore::new(&path);

    let empty = store.load().expect("missing file tolerated");
    assert_eq!(empty, AuthTokens::default());
    assert!(!empty.is_signed_in("provider_a"));
    assert!(!empty.is_signed_in("provider_b"));
    assert!(!empty.has_credentials("provider_b"));

    fs::create_dir_all(&dir).expect("mkdir");
    fs::write(&path, b"{not valid json!!!").expect("write corrupt");
    let recovered = store.load().expect("corrupt json tolerated");
    assert_eq!(recovered, AuthTokens::default());

    fs::write(&path, br#"{"version": 99}"#).expect("write bad version");
    let bad_ver = store.load().expect("bad version tolerated");
    assert_eq!(bad_ver, AuthTokens::default());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn token_store_clear_service_and_delete_on_sign_out() {
    let dir = unique_test_dir("signout");
    let path = dir.join("tokens.json");
    let store = TokenStore::new(&path);

    store
        .save_tokens(
            "provider_a",
            ServiceTokens {
                access_token: "pa_tok_1".to_owned(),
                refresh_token: "pa_ref_1".to_owned(),
                expires_at_ms: 1_700_000_500_000,
            },
        )
        .expect("save provider_a");
    store
        .save_tokens(
            "provider_b",
            ServiceTokens {
                access_token: "pb_tok_1".to_owned(),
                refresh_token: "pb_ref_1".to_owned(),
                expires_at_ms: 1_700_000_500_000,
            },
        )
        .expect("save provider_b");
    assert!(path.exists());

    // Sign out provider_a -> provider_b remains, file still exists
    let after_a = store
        .clear_provider("provider_a")
        .expect("clear provider_a");
    assert!(!after_a.is_signed_in("provider_a"));
    assert!(after_a.is_signed_in("provider_b"));
    assert!(path.exists());

    // Sign out provider_b -> nothing left, file is deleted
    let after_b = store
        .clear_provider("provider_b")
        .expect("clear provider_b");
    assert!(!after_b.is_signed_in("provider_b"));
    assert!(!path.exists(), "empty token file should be deleted on sign-out");

    store.clear_all().expect("idempotent clear_all");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn token_store_debug_redacts_all_secrets() {
    let api_key = concat!("AIza", "SecretKey99").to_owned();
    let client_secret = concat!("GOCSPX-", "SecretVal99").to_owned();
    let mut tokens_map = BTreeMap::new();
    tokens_map.insert(
        "provider_a".to_owned(),
        ServiceTokens {
            access_token: "pa_super_secret_access".to_owned(),
            refresh_token: "pa_super_secret_refresh".to_owned(),
            expires_at_ms: 1_700_000_000_000,
        },
    );
    let mut creds_map = BTreeMap::new();
    creds_map.insert(
        "provider_b".to_owned(),
        ApiCredentials {
            api_key: api_key.clone(),
            client_id: "123456789-cid.apps.googleusercontent.com".to_owned(),
            client_secret: client_secret.clone(),
        },
    );
    let auth = AuthTokens {
        version: 1,
        tokens: tokens_map,
        credentials: creds_map,
    };

    let dbg = format!("{auth:?}");
    assert!(dbg.contains("[REDACTED]"));
    assert!(!dbg.contains("pa_super_secret_access"));
    assert!(!dbg.contains("pa_super_secret_refresh"));
    assert!(!dbg.contains(&api_key));
    assert!(!dbg.contains(&client_secret));
}
