//! Acceptance tests for D3 `vault-encfs` keyfile hardening and legacy token import.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use contracts::data::{ScopedSecretVault, SecretValue};
use vault_encfs::{EncfsVault, ImportReport};

fn assert_scoped_secret_vault<V: ScopedSecretVault>(_: &V) {}

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "tvos-d3-{prefix}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[test]
fn open_with_keyfile_creates_0700_dir_and_0600_32byte_keyfile_atomically() {
    let root = TempDir::new("first-boot");
    let vault_dir = root.path().join("vault");
    let keyfile = root.path().join("keys").join("vault.key");

    let vault = EncfsVault::open_with_keyfile(&vault_dir, &keyfile)
        .expect("first boot open_with_keyfile must succeed");
    assert_scoped_secret_vault(&vault);

    let key_bytes = fs::read(&keyfile).expect("keyfile must exist after first boot");
    assert_eq!(key_bytes.len(), 32, "generated keyfile must be exactly 32 bytes");
    assert!(key_bytes.iter().any(|&b| b != 0), "generated key must not be all zeros");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let dir_mode = fs::metadata(&vault_dir).expect("vault dir metadata").permissions().mode() & 0o777;
        let key_mode = fs::metadata(&keyfile).expect("keyfile metadata").permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o700, "vault dir must have 0700 permissions");
        assert_eq!(key_mode, 0o600, "keyfile must have 0600 permissions");
    }

    let key_dir_entries: Vec<String> = fs::read_dir(keyfile.parent().unwrap())
        .expect("read key dir")
        .map(|e| e.expect("dir entry").file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(key_dir_entries, vec!["vault.key".to_owned()]);

    vault
        .put_secret("sweettv", "access_token", SecretValue::new("st-tok-first-boot"))
        .expect("put_secret must succeed");
    drop(vault);

    let reopened = EncfsVault::open_with_keyfile(&vault_dir, &keyfile)
        .expect("reopen with generated keyfile must succeed");
    assert_eq!(
        reopened
            .get_secret("sweettv", "access_token")
            .expect("get_secret")
            .expect("present")
            .expose(),
        "st-tok-first-boot"
    );
}

#[cfg(unix)]
#[test]
fn open_with_keyfile_rejects_symlink_keyfile() {
    use std::os::unix::fs::{symlink, PermissionsExt};

    let root = TempDir::new("symlink-key");
    let vault_dir = root.path().join("vault");
    let real_key = root.path().join("real.key");
    let link_key = root.path().join("link.key");

    fs::write(&real_key, [0x5au8; 32]).expect("write real key");
    fs::set_permissions(&real_key, fs::Permissions::from_mode(0o600)).expect("chmod 0600");
    symlink(&real_key, &link_key).expect("create symlink");

    let err = EncfsVault::open_with_keyfile(&vault_dir, &link_key)
        .expect_err("symlink keyfile must be rejected");
    let msg = format!("{err:?}");
    assert!(
        msg.to_lowercase().contains("symlink"),
        "error must mention symlink rejection, got: {msg}"
    );
}

#[cfg(unix)]
#[test]
fn open_with_keyfile_rejects_0644_permissions() {
    use std::os::unix::fs::PermissionsExt;

    let root = TempDir::new("bad-mode");
    let vault_dir = root.path().join("vault");
    let keyfile = root.path().join("vault.key");

    fs::write(&keyfile, [0x3cu8; 32]).expect("write keyfile");
    fs::set_permissions(&keyfile, fs::Permissions::from_mode(0o644)).expect("chmod 0644");

    let err = EncfsVault::open_with_keyfile(&vault_dir, &keyfile)
        .expect_err("0644 keyfile must be rejected");
    let msg = format!("{err:?}");
    assert!(
        msg.to_lowercase().contains("permission") || msg.to_lowercase().contains("mode"),
        "error must mention permission/mode rejection, got: {msg}"
    );
}

#[test]
fn open_with_keyfile_rejects_wrong_length_keyfile() {
    let root = TempDir::new("bad-len");
    let vault_dir = root.path().join("vault");
    let keyfile = root.path().join("short.key");

    fs::write(&keyfile, [0x11u8; 16]).expect("write short key");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&keyfile, fs::Permissions::from_mode(0o600)).expect("chmod 0600");
    }

    let err = EncfsVault::open_with_keyfile(&vault_dir, &keyfile)
        .expect_err("short keyfile must be rejected");
    let msg = format!("{err:?}");
    assert!(
        msg.to_lowercase().contains("32") || msg.to_lowercase().contains("length"),
        "error must mention key length, got: {msg}"
    );
}

#[test]
fn import_legacy_tokens_json_is_read_only_idempotent_and_redacts_secrets() {
    let root = TempDir::new("import-json");
    let vault_dir = root.path().join("vault");
    let keyfile = root.path().join("vault.key");
    let tokens_path = root.path().join("tokens.json");

    let sweet_access = "SWEETTV_ACCESS_SECRET_ALPHA_001";
    let sweet_refresh = "SWEETTV_REFRESH_SECRET_BETA_002";
    let yt_access = "YOUTUBE_ACCESS_SECRET_GAMMA_003";
    let yt_api_key = "YOUTUBE_API_KEY_SECRET_DELTA_004";
    let yt_client_secret = "YOUTUBE_CLIENT_SECRET_EPSILON_005";

    let raw_json = format!(
        r#"{{
  "version": 1,
  "tokens": {{
    "sweettv": {{
      "access_token": "{sweet_access}",
      "refresh_token": "{sweet_refresh}",
      "expires_at_ms": 1700000060000
    }},
    "youtube": {{
      "access_token": "{yt_access}",
      "refresh_token": "",
      "expires_at_ms": 1700000120000
    }}
  }},
  "credentials": {{
    "youtube": {{
      "api_key": "{yt_api_key}",
      "client_id": "12345-client.apps.example.com",
      "client_secret": "{yt_client_secret}"
    }}
  }}
}}"#
    );
    fs::write(&tokens_path, &raw_json).expect("write tokens.json");

    let vault = EncfsVault::open_with_keyfile(&vault_dir, &keyfile).expect("open vault");
    let first: ImportReport = vault
        .import_legacy_tokens_json(&tokens_path)
        .expect("first tokens.json import must succeed");
    assert!(first.imported_count >= 5, "expected at least 5 imported entries, got: {first:?}");
    assert_eq!(first.skipped_count, 0);

    let report_dbg = format!("{first:?}");
    let vault_dbg = format!("{vault:?}");
    for secret in [sweet_access, sweet_refresh, yt_access, yt_api_key, yt_client_secret] {
        assert!(!report_dbg.contains(secret), "ImportReport leaked secret");
        assert!(!vault_dbg.contains(secret), "EncfsVault Debug leaked secret");
    }

    assert_eq!(
        vault.get_secret("sweettv", "access_token").expect("get").expect("present").expose(),
        sweet_access
    );
    assert_eq!(
        vault.get_secret("sweettv", "refresh_token").expect("get").expect("present").expose(),
        sweet_refresh
    );
    assert_eq!(
        vault.get_secret("youtube", "access_token").expect("get").expect("present").expose(),
        yt_access
    );
    assert_eq!(
        vault.get_secret("youtube", "api_key").expect("get").expect("present").expose(),
        yt_api_key
    );
    assert_eq!(
        vault.get_secret("youtube", "client_secret").expect("get").expect("present").expose(),
        yt_client_secret
    );

    assert_eq!(fs::read_to_string(&tokens_path).expect("re-read"), raw_json);

    let second = vault
        .import_legacy_tokens_json(&tokens_path)
        .expect("second tokens.json import must succeed");
    assert_eq!(second.imported_count, 0);
    assert_eq!(second.skipped_count, first.imported_count);

    let bad_path = root.path().join("bad_tokens.json");
    let bad_secret = "MALFORMED_FILE_SECRET_ZZZ999";
    fs::write(&bad_path, format!("{{not-json {bad_secret}")).expect("write bad json");
    let err = vault
        .import_legacy_tokens_json(&bad_path)
        .expect_err("malformed json must fail");
    let err_dbg = format!("{err:?}");
    assert!(
        !err_dbg.contains(bad_secret),
        "error message leaked raw file secret: {err_dbg}"
    );
}

#[test]
fn import_legacy_settings_xml_is_read_only_idempotent_and_redacts_secrets() {
    let root = TempDir::new("import-xml");
    let vault_dir = root.path().join("vault");
    let keyfile = root.path().join("vault.key");
    let xml_path = root.path().join("settings.xml");

    let bearer = "Bearer XML_BEARER_SECRET_AAA111";
    let refresh = "XML_REFRESH_SECRET_BBB222";
    let raw_xml = format!(
        r#"<settings version="2">
    <setting id="bearer">{bearer}</setting>
    <setting id="refresh_token">{refresh}</setting>
    <setting id="uuid">11111111-2222-3333-4444-555555555555</setting>
</settings>"#
    );
    fs::write(&xml_path, &raw_xml).expect("write settings.xml");

    let vault = EncfsVault::open_with_keyfile(&vault_dir, &keyfile).expect("open vault");
    let first = vault
        .import_legacy_settings_xml("sweettv", &xml_path)
        .expect("first settings.xml import must succeed");
    assert_eq!(first.imported_count, 3);
    assert_eq!(first.skipped_count, 0);

    assert_eq!(
        vault.get_secret("sweettv", "access_token").expect("get").expect("present").expose(),
        bearer
    );
    assert_eq!(
        vault.get_secret("sweettv", "refresh_token").expect("get").expect("present").expose(),
        refresh
    );
    assert_eq!(
        vault.get_secret("sweettv", "uuid").expect("get").expect("present").expose(),
        "11111111-2222-3333-4444-555555555555"
    );

    assert_eq!(fs::read_to_string(&xml_path).expect("re-read xml"), raw_xml);

    let second = vault
        .import_legacy_settings_xml("sweettv", &xml_path)
        .expect("second settings.xml import must succeed");
    assert_eq!(second.imported_count, 0);
    assert_eq!(second.skipped_count, 3);

    let vault_dbg = format!("{vault:?}");
    assert!(!vault_dbg.contains(bearer));
    assert!(!vault_dbg.contains(refresh));
}
