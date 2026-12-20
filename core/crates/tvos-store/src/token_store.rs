use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::error::StoreError;

pub const TOKEN_STORE_SCHEMA_VERSION: u8 = 1;
static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceTokens {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at_ms: i64,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiCredentials {
    pub api_key: String,
    pub client_id: String,
    pub client_secret: String,
}

impl fmt::Debug for ServiceTokens {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "ServiceTokens {{ access_token: [REDACTED], refresh_token: [REDACTED], expires_at_ms: {} }}",
            self.expires_at_ms
        )
    }
}

impl fmt::Debug for ApiCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "ApiCredentials {{ api_key: [REDACTED], client_id: {:?}, client_secret: [REDACTED] }}",
            self.client_id
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthTokens {
    pub version: u8,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tokens: BTreeMap<String, ServiceTokens>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub credentials: BTreeMap<String, ApiCredentials>,
}

impl Default for AuthTokens {
    fn default() -> Self {
        Self {
            version: TOKEN_STORE_SCHEMA_VERSION,
            tokens: BTreeMap::new(),
            credentials: BTreeMap::new(),
        }
    }
}

impl AuthTokens {
    pub fn is_signed_in(&self, provider: &str) -> bool {
        self.tokens
            .get(provider)
            .is_some_and(|t| !t.access_token.is_empty() || !t.refresh_token.is_empty())
    }

    pub fn has_credentials(&self, provider: &str) -> bool {
        self.credentials.get(provider).is_some_and(|c| {
            !c.api_key.is_empty() && !c.client_id.is_empty() && !c.client_secret.is_empty()
        })
    }

    pub fn is_empty(&self) -> bool {
        self.tokens.is_empty() && self.credentials.is_empty()
    }
}

/// Atomic `0600` JSON token store with corrupt-file tolerance and zero secret logging.
#[derive(Debug, Clone)]
pub struct TokenStore {
    path: PathBuf,
}

impl TokenStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&self) -> Result<AuthTokens, StoreError> {
        let raw = match fs::read_to_string(&self.path) {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(AuthTokens::default()),
            Err(e) => return Err(StoreError::Io(e)),
        };
        match serde_json::from_str::<AuthTokens>(&raw) {
            Ok(p) if p.version == TOKEN_STORE_SCHEMA_VERSION => Ok(p),
            _ => Ok(AuthTokens::default()),
        }
    }

    pub fn save(&self, tokens: &AuthTokens) -> Result<(), StoreError> {
        let parent = self
            .path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent)?;
        let mut norm = tokens.clone();
        norm.version = TOKEN_STORE_SCHEMA_VERSION;
        let payload = serde_json::to_vec_pretty(&norm)?;
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = parent.join(format!(".tokens.{}.{seq:08x}.tmp", std::process::id()));

        let write_res = (|| -> std::io::Result<()> {
            let mut opts = OpenOptions::new();
            opts.create_new(true).write(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            let mut file = opts.open(&tmp)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                file.set_permissions(fs::Permissions::from_mode(0o600))?;
            }
            file.write_all(&payload)?;
            file.sync_all()
        })();

        if let Err(err) = write_res {
            let _ = fs::remove_file(&tmp);
            return Err(StoreError::Io(err));
        }
        if let Err(err) = fs::rename(&tmp, &self.path) {
            let _ = fs::remove_file(&tmp);
            return Err(StoreError::Io(err));
        }
        Ok(())
    }

    pub fn save_tokens(
        &self,
        provider: &str,
        tokens: ServiceTokens,
    ) -> Result<AuthTokens, StoreError> {
        let mut cur = self.load()?;
        cur.tokens.insert(provider.to_owned(), tokens);
        self.save(&cur)?;
        Ok(cur)
    }

    pub fn save_credentials(
        &self,
        provider: &str,
        creds: ApiCredentials,
    ) -> Result<AuthTokens, StoreError> {
        let mut cur = self.load()?;
        cur.credentials.insert(provider.to_owned(), creds);
        self.save(&cur)?;
        Ok(cur)
    }

    pub fn clear_provider(&self, provider: &str) -> Result<AuthTokens, StoreError> {
        let mut cur = self.load()?;
        cur.tokens.remove(provider);
        if cur.is_empty() {
            self.clear_all()?;
        } else {
            self.save(&cur)?;
        }
        Ok(cur)
    }

    pub fn clear_all(&self) -> Result<(), StoreError> {
        match fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(StoreError::Io(e)),
        }
    }
}
