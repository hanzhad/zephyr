//! Keyfile hardening, safe key zeroization, and read-only legacy token importers.

use std::collections::HashMap;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use contracts::data::{DataError, ScopedSecretVault, SecretValue};

use crate::{storage_err, EncfsVault};

const KEY_LEN: usize = 32;

/// Summary counts returned by read-only legacy credential importers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportReport {
    pub imported_count: usize,
    pub skipped_count: usize,
}

impl EncfsVault {
    /// Opens or initializes an encrypted vault using a validated 32-byte keyfile.
    pub fn open_with_keyfile(vault_dir: impl AsRef<Path>, keyfile_path: impl AsRef<Path>) -> Result<Self, DataError> {
        let vault_dir = vault_dir.as_ref();
        ensure_private_dir(vault_dir, "vault directory")?;
        let mut key = load_or_create_keyfile(keyfile_path.as_ref())?;
        let result = Self::open(vault_dir, key);
        zeroize_bytes(&mut key);
        result
    }

    /// Read-only idempotent importer for legacy `tokens.json` into `"sweettv"` and `"youtube"`.
    pub fn import_legacy_tokens_json(&self, path: impl AsRef<Path>) -> Result<ImportReport, DataError> {
        let raw = read_regular_file(path.as_ref(), "tokens.json")?;
        let parsed = parse_tokens_json(&raw)?;
        let mut report = ImportReport::default();
        for (scope, entries) in parsed {
            for (key, value) in entries { self.import_if_absent(&scope, &key, &value, &mut report)?; }
        }
        Ok(report)
    }

    /// Read-only idempotent importer for legacy `settings.xml` into `scope`.
    pub fn import_legacy_settings_xml(&self, scope: &str, path: impl AsRef<Path>) -> Result<ImportReport, DataError> {
        let raw = read_regular_file(path.as_ref(), "settings.xml")?;
        let mut report = ImportReport::default();
        for (key, value) in parse_settings_xml(&raw) {
            self.import_if_absent(scope, &key, &value, &mut report)?;
        }
        Ok(report)
    }

    fn import_if_absent(&self, scope: &str, key: &str, value: &str, report: &mut ImportReport) -> Result<(), DataError> {
        if value.is_empty() { return Ok(()); }
        if self.get_secret(scope, key)?.is_some() {
            report.skipped_count += 1;
            return Ok(());
        }
        self.put_secret(scope, key, SecretValue::new(value.to_owned()))?;
        report.imported_count += 1;
        Ok(())
    }
}

pub(crate) fn zeroize_bytes(bytes: &mut [u8]) {
    for b in bytes.iter_mut() { *b = 0; }
    std::hint::black_box(bytes);
}

fn ensure_private_dir(dir: &Path, label: &str) -> Result<(), DataError> {
    match fs::symlink_metadata(dir) {
        Ok(meta) if meta.file_type().is_symlink() => Err(storage_err(format!("{label} must not be a symlink"))),
        Ok(meta) if !meta.file_type().is_dir() => Err(storage_err(format!("{label} must be a directory"))),
        Ok(meta) => check_owner_uid(&meta, label),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let mut b = DirBuilder::new();
            b.recursive(true);
            #[cfg(unix)]
            { use std::os::unix::fs::DirBuilderExt; b.mode(0o700); }
            b.create(dir).map_err(|e| storage_err(format!("create {label}: {e}")))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
                    .map_err(|e| storage_err(format!("chmod 0700 {label}: {e}")))?;
            }
            Ok(())
        }
        Err(e) => Err(storage_err(format!("inspect {label}: {e}"))),
    }
}

fn load_or_create_keyfile(path: &Path) -> Result<[u8; KEY_LEN], DataError> {
    match fs::symlink_metadata(path) {
        Ok(meta) => read_validated_keyfile(path, &meta),
        Err(e) if e.kind() == io::ErrorKind::NotFound => create_keyfile_atomic(path),
        Err(e) => Err(storage_err(format!("inspect keyfile: {e}"))),
    }
}

fn read_validated_keyfile(path: &Path, meta: &fs::Metadata) -> Result<[u8; KEY_LEN], DataError> {
    if meta.file_type().is_symlink() { return Err(storage_err("keyfile must not be a symlink")); }
    if !meta.file_type().is_file() { return Err(storage_err("keyfile must be a regular file")); }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = meta.permissions().mode() & 0o777;
        if (mode & 0o077) != 0 {
            return Err(storage_err(format!("keyfile permissions too permissive (mode {mode:04o})")));
        }
    }
    check_owner_uid(meta, "keyfile")?;
    let mut buf = Vec::with_capacity(KEY_LEN + 1);
    File::open(path).map_err(|e| storage_err(format!("open keyfile: {e}")))?
        .take((KEY_LEN + 1) as u64).read_to_end(&mut buf)
        .map_err(|e| storage_err(format!("read keyfile: {e}")))?;
    if buf.len() != KEY_LEN {
        zeroize_bytes(&mut buf);
        return Err(storage_err("keyfile must be exactly 32 bytes in length"));
    }
    let mut key = [0u8; KEY_LEN];
    key.copy_from_slice(&buf);
    zeroize_bytes(&mut buf);
    Ok(key)
}

fn load_existing_keyfile(path: &Path) -> Result<[u8; KEY_LEN], DataError> {
    let meta = fs::symlink_metadata(path).map_err(|e| storage_err(format!("inspect keyfile: {e}")))?;
    read_validated_keyfile(path, &meta)
}

fn create_keyfile_atomic(path: &Path) -> Result<[u8; KEY_LEN], DataError> {
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    if parent != Path::new(".") { ensure_private_dir(parent, "keyfile directory")?; }
    let mut key = [0u8; KEY_LEN];
    File::open("/dev/urandom").map_err(|e| storage_err(format!("open /dev/urandom for keyfile: {e}")))?
        .read_exact(&mut key)
        .map_err(|e| { zeroize_bytes(&mut key); storage_err(format!("generate keyfile entropy: {e}")) })?;

    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("vault.key");
    let tmp = parent.join(format!(".{name}.tmp.{}.{}", std::process::id(), TMP_SEQ.fetch_add(1, Ordering::Relaxed)));
    let res = (|| -> io::Result<()> {
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        { use std::os::unix::fs::OpenOptionsExt; opts.mode(0o600); }
        let mut file = opts.open(&tmp)?;
        file.write_all(&key)?;
        file.sync_all()?;
        drop(file);
        fs::hard_link(&tmp, path)
    })();
    let _ = fs::remove_file(&tmp);
    match res {
        Ok(()) => Ok(key),
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
            zeroize_bytes(&mut key);
            load_existing_keyfile(path)
        }
        Err(err) => {
            zeroize_bytes(&mut key);
            Err(storage_err(format!("create keyfile atomically: {err}")))
        }
    }
}

#[cfg(target_os = "linux")]
fn check_owner_uid(meta: &fs::Metadata, label: &str) -> Result<(), DataError> {
    use std::os::unix::fs::MetadataExt;
    let status = fs::read_to_string("/proc/self/status").map_err(|e| storage_err(format!("read process uid: {e}")))?;
    let euid = status.lines().find_map(|l| l.strip_prefix("Uid:"))
        .and_then(|r| r.split_whitespace().nth(1)).and_then(|s| s.parse::<u32>().ok())
        .ok_or_else(|| storage_err("unable to parse effective uid"))?;
    if meta.uid() != euid { return Err(storage_err(format!("{label} owner uid mismatch"))); }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn check_owner_uid(_meta: &fs::Metadata, _label: &str) -> Result<(), DataError> { Ok(()) }

fn read_regular_file(path: &Path, label: &str) -> Result<String, DataError> {
    let meta = fs::symlink_metadata(path).map_err(|_| storage_err(format!("cannot access {label}")))?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(storage_err(format!("{label} must be a regular non-symlink file")));
    }
    fs::read_to_string(path).map_err(|_| storage_err(format!("cannot read {label}")))
}

fn normalize_scope(provider: &str) -> Option<&'static str> {
    match provider.to_ascii_lowercase().as_str() {
        "sweettv" | "sweet_tv" | "sweet.tv" => Some("sweettv"),
        "youtube" | "yt" => Some("youtube"),
        _ => None,
    }
}

fn parse_tokens_json(input: &str) -> Result<HashMap<String, Vec<(String, String)>>, DataError> {
    let mut p = JsonParser { s: input.as_bytes(), pos: 0 };
    let root = p.obj()?;
    p.ws();
    if p.pos != p.s.len() { return Err(storage_err("invalid tokens.json syntax")); }
    let mut out: HashMap<String, Vec<(String, String)>> = HashMap::new();
    for (sec, keys) in [("tokens", &["access_token", "refresh_token"][..]), ("credentials", &["api_key", "client_id", "client_secret"][..])] {
        let Some(JsonVal::Obj(providers)) = root.get(sec) else { continue };
        for (prov, val) in providers {
            let (Some(scope), JsonVal::Obj(fields)) = (normalize_scope(prov), val) else { continue };
            let bucket = out.entry(scope.to_owned()).or_default();
            for &k in keys {
                if let Some(JsonVal::Str(v)) = fields.get(k) {
                    if !v.is_empty() { bucket.push((k.to_owned(), v.clone())); }
                }
            }
        }
    }
    Ok(out)
}

enum JsonVal { Str(String), Obj(HashMap<String, JsonVal>), Other }
struct JsonParser<'a> { s: &'a [u8], pos: usize }

impl<'a> JsonParser<'a> {
    fn ws(&mut self) {
        while matches!(self.s.get(self.pos), Some(b' ' | b'\t' | b'\r' | b'\n')) { self.pos += 1; }
    }
    fn expect(&mut self, ch: u8) -> Result<(), DataError> {
        self.ws();
        if self.s.get(self.pos) == Some(&ch) { self.pos += 1; Ok(()) } else { Err(storage_err("invalid tokens.json syntax")) }
    }
    fn obj(&mut self) -> Result<HashMap<String, JsonVal>, DataError> {
        self.expect(b'{')?;
        let mut map = HashMap::new();
        self.ws();
        if self.s.get(self.pos) == Some(&b'}') { self.pos += 1; return Ok(map); }
        loop {
            let k = self.str()?;
            self.expect(b':')?;
            map.insert(k, self.val()?);
            self.ws();
            match self.s.get(self.pos) {
                Some(b',') => self.pos += 1,
                Some(b'}') => { self.pos += 1; return Ok(map); }
                _ => return Err(storage_err("invalid tokens.json syntax")),
            }
        }
    }
    fn val(&mut self) -> Result<JsonVal, DataError> {
        self.ws();
        match self.s.get(self.pos) {
            Some(b'"') => self.str().map(JsonVal::Str),
            Some(b'{') => self.obj().map(JsonVal::Obj),
            Some(b'[') => {
                self.expect(b'[')?; self.ws();
                if self.s.get(self.pos) == Some(&b']') { self.pos += 1; return Ok(JsonVal::Other); }
                loop {
                    let _ = self.val()?; self.ws();
                    match self.s.get(self.pos) {
                        Some(b',') => self.pos += 1,
                        Some(b']') => { self.pos += 1; return Ok(JsonVal::Other); }
                        _ => return Err(storage_err("invalid tokens.json syntax")),
                    }
                }
            }
            Some(b't') => self.lit(b"true"),
            Some(b'f') => self.lit(b"false"),
            Some(b'n') => self.lit(b"null"),
            Some(b'-' | b'0'..=b'9') => {
                while matches!(self.s.get(self.pos), Some(b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E')) { self.pos += 1; }
                Ok(JsonVal::Other)
            }
            _ => Err(storage_err("invalid tokens.json syntax")),
        }
    }
    fn lit(&mut self, lit: &[u8]) -> Result<JsonVal, DataError> {
        if self.s[self.pos..].starts_with(lit) { self.pos += lit.len(); Ok(JsonVal::Other) } else { Err(storage_err("invalid tokens.json syntax")) }
    }
    fn str(&mut self) -> Result<String, DataError> {
        self.expect(b'"')?;
        let mut out = Vec::new();
        while let Some(&b) = self.s.get(self.pos) {
            self.pos += 1;
            if b == b'"' { return String::from_utf8(out).map_err(|_| storage_err("invalid tokens.json utf-8")); }
            if b != b'\\' { out.push(b); continue; }
            let esc = *self.s.get(self.pos).ok_or_else(|| storage_err("invalid tokens.json string"))?;
            self.pos += 1;
            match esc {
                b'"' | b'\\' | b'/' => out.push(esc),
                b'b' => out.push(0x08), b'f' => out.push(0x0c), b'n' => out.push(b'\n'), b'r' => out.push(b'\r'), b't' => out.push(b'\t'),
                b'u' => {
                    let end = self.pos.checked_add(4).filter(|&e| e <= self.s.len()).ok_or_else(|| storage_err("invalid tokens.json escape"))?;
                    let hex = std::str::from_utf8(&self.s[self.pos..end]).map_err(|_| storage_err("invalid tokens.json escape"))?;
                    let ch = char::from_u32(u32::from_str_radix(hex, 16).map_err(|_| storage_err("invalid tokens.json escape"))?)
                        .ok_or_else(|| storage_err("invalid tokens.json escape"))?;
                    let mut enc = [0u8; 4]; out.extend_from_slice(ch.encode_utf8(&mut enc).as_bytes());
                    self.pos = end;
                }
                _ => return Err(storage_err("invalid tokens.json escape")),
            }
        }
        Err(storage_err("unterminated tokens.json string"))
    }
}

fn find_tag_end(s: &str) -> Option<usize> {
    let mut quote: Option<u8> = None;
    for (i, &b) in s.as_bytes().iter().enumerate() {
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => return Some(i),
            None => {}
        }
    }
    None
}

fn extract_attr_id(attrs: &str) -> Option<&str> {
    let bytes = attrs.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() { i += 1; }
        if i >= bytes.len() || bytes[i] == b'/' { break; }
        let name_start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' && bytes[i] != b'/' {
            i += 1;
        }
        let name = &attrs[name_start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() { i += 1; }
        if i >= bytes.len() || bytes[i] != b'=' { continue; }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() { i += 1; }
        let Some(&quote) = bytes.get(i).filter(|&&b| b == b'"' || b == b'\'') else { continue };
        i += 1;
        let val_start = i;
        while i < bytes.len() && bytes[i] != quote { i += 1; }
        let val_end = i;
        if i < bytes.len() { i += 1; }
        if name == "id" {
            return Some(&attrs[val_start..val_end]);
        }
    }
    None
}

fn parse_settings_xml(xml: &str) -> Vec<(String, String)> {
    const OPEN: &str = "<setting";
    const CLOSE: &str = "</setting>";
    let (mut entries, mut rest) = (Vec::new(), xml);
    while let Some(idx) = rest.find(OPEN) {
        let after_open = &rest[idx + OPEN.len()..];
        let next = after_open.as_bytes().first().copied();
        if !matches!(next, Some(b) if b.is_ascii_whitespace() || b == b'>' || b == b'/') {
            rest = after_open;
            continue;
        }
        let Some(gt) = find_tag_end(after_open) else { break };
        let attrs = &after_open[..gt];
        rest = &after_open[gt + 1..];
        if attrs.trim_end().ends_with('/') {
            continue;
        }
        let Some(end) = rest.find(CLOSE) else { break };
        let val = rest[..end].trim();
        rest = &rest[end + CLOSE.len()..];
        let Some(id) = extract_attr_id(attrs) else { continue };
        let dest = match id {
            "bearer" | "access_token" | "token" => "access_token",
            "refresh_token" => "refresh_token",
            "api_key" => "api_key",
            "client_id" => "client_id",
            "client_secret" => "client_secret",
            "uuid" | "guid" => "uuid",
            "mac" => "mac",
            _ => continue,
        };
        if !val.is_empty() { entries.push((dest.to_owned(), val.to_owned())); }
    }
    entries
}
