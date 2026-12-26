//! Regression tests for PR #131 review fixes in `vault-encfs`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Barrier};
use std::thread;

use contracts::data::{ScopedSecretVault, SecretValue};
use vault_encfs::EncfsVault;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "tvos-d3-review-{prefix}-{}-{id}",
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
fn concurrent_open_with_keyfile_preserves_single_winning_key() {
    let dir = TempDir::new("concurrent-keyfile");
    let key_path = Arc::new(dir.path().join("keys").join("vault.key"));

    let threads = 8;
    let barrier = Arc::new(Barrier::new(threads));
    let mut handles = Vec::with_capacity(threads);

    for idx in 0..threads {
        let sub_dir = dir.path().join(format!("vault-{idx}"));
        let key_path = Arc::clone(&key_path);
        let barrier = Arc::clone(&barrier);
        handles.push(thread::spawn(move || {
            barrier.wait();
            let vault = EncfsVault::open_with_keyfile(&sub_dir, &*key_path)
                .expect("concurrent open_with_keyfile should succeed");
            vault
                .put_secret("sweettv", "owner", SecretValue::new(format!("val-{idx}")))
                .expect("write secret with winning key");
            sub_dir
        }));
    }

    let sub_dirs: Vec<PathBuf> = handles
        .into_iter()
        .map(|h| h.join().expect("thread should not panic"))
        .collect();

    let key_bytes = fs::read(&*key_path).expect("read winning keyfile");
    assert_eq!(key_bytes.len(), 32);
    let mut winning_key = [0u8; 32];
    winning_key.copy_from_slice(&key_bytes);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::symlink_metadata(&*key_path)
            .expect("keyfile metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }

    for (idx, sub_dir) in sub_dirs.iter().enumerate() {
        let reopened = EncfsVault::open(sub_dir, winning_key)
            .expect("winning keyfile must decrypt every concurrent vault");
        let got = reopened
            .get_secret("sweettv", "owner")
            .expect("read secret from reopened vault")
            .expect("secret must exist on reopened vault");
        assert_eq!(got.expose(), format!("val-{idx}"));
    }
}

#[test]
fn settings_xml_skips_self_closing_and_parses_following_setting() {
    let dir = TempDir::new("xml-self-closing");
    let xml_path = dir.path().join("settings.xml");
    fs::write(
        &xml_path,
        r#"<settings><setting id="uuid" default="true"/><setting id="bearer">TOK</setting></settings>"#,
    )
    .expect("write settings.xml");

    let vault = EncfsVault::open_with_keyfile(dir.path().join("vault"), dir.path().join("vault.key"))
        .expect("open vault");
    let report = vault
        .import_legacy_settings_xml("sweettv", &xml_path)
        .expect("import settings.xml");

    assert_eq!(report.imported_count, 1);
    assert_eq!(report.skipped_count, 0);
    assert!(
        vault.get_secret("sweettv", "uuid").expect("get uuid").is_none(),
        "self-closing uuid tag must not capture following setting value"
    );
    let token = vault
        .get_secret("sweettv", "access_token")
        .expect("get access_token")
        .expect("bearer setting must be imported");
    assert_eq!(token.expose(), "TOK");
}

#[test]
fn settings_xml_matches_id_only_as_whole_attribute_name() {
    let dir = TempDir::new("xml-whole-attr");
    let xml_path = dir.path().join("settings.xml");
    fs::write(
        &xml_path,
        r#"<settings><setting guid="not-an-id">IGNORED</setting><setting guid="other" id="bearer">REAL</setting></settings>"#,
    )
    .expect("write settings.xml");

    let vault = EncfsVault::open_with_keyfile(dir.path().join("vault"), dir.path().join("vault.key"))
        .expect("open vault");
    let report = vault
        .import_legacy_settings_xml("sweettv", &xml_path)
        .expect("import settings.xml");

    assert_eq!(report.imported_count, 1);
    assert!(
        vault.get_secret("sweettv", "uuid").expect("get uuid").is_none(),
        "guid attribute must not substring-match id"
    );
    let token = vault
        .get_secret("sweettv", "access_token")
        .expect("get access_token")
        .expect("real id=bearer must be imported");
    assert_eq!(token.expose(), "REAL");
}

#[test]
fn settings_xml_handles_self_closing_between_valid_settings() {
    let dir = TempDir::new("xml-mixed");
    let xml_path = dir.path().join("settings.xml");
    fs::write(
        &xml_path,
        r#"<settings><setting id="uuid">U-1</setting><setting id="refresh_token" default="true"/><setting id="mac">AA:BB</setting></settings>"#,
    )
    .expect("write settings.xml");

    let vault = EncfsVault::open_with_keyfile(dir.path().join("vault"), dir.path().join("vault.key"))
        .expect("open vault");
    let report = vault
        .import_legacy_settings_xml("sweettv", &xml_path)
        .expect("import settings.xml");

    assert_eq!(report.imported_count, 2);
    assert_eq!(
        vault.get_secret("sweettv", "uuid").expect("get uuid").expect("uuid").expose(),
        "U-1"
    );
    assert!(vault.get_secret("sweettv", "refresh_token").expect("get refresh_token").is_none());
    assert_eq!(
        vault.get_secret("sweettv", "mac").expect("get mac").expect("mac").expose(),
        "AA:BB"
    );
}
