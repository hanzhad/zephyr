//! Direct Widevine CENC CDM bridge (`libwidevinecdm.so` via `dlopen`) and test fake.

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use thiserror::Error;
use tvos_protocol::{CommandErrorCode, PlayerControlError};

pub use crate::drm::CencSubsample;
use crate::drm::{WvDecrypter, WvError};

pub const DEFAULT_WIDEVINE_CDM_PATH: &str = "/usr/lib/chromium-browser/libwidevinecdm.so";
pub const WIDEVINE_CDM_PATH_ENV: &str = "ZEPHYR_WIDEVINE_CDM_PATH";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LicenseChallenge { pub session_id: String, pub payload: Vec<u8> }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CencSample<'a> { pub key_id: &'a [u8], pub iv: &'a [u8], pub data: &'a [u8], pub subsamples: &'a [CencSubsample] }

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum WidevineError {
    #[error("failed to load Widevine CDM: {0}")] CdmLoad(String),
    #[error("Widevine CDM symbol missing: {0}")] CdmSymbolMissing(String),
    #[error("Widevine session not found: {0}")] SessionNotFound(String),
    #[error("Widevine session already closed: {0}")] SessionClosed(String),
    #[error("invalid PSSH or init data: {0}")] InvalidPssh(String),
    #[error("invalid license payload: {0}")] InvalidLicense(String),
    #[error("license required before decrypt for session: {0}")] LicenseRequired(String),
    #[error("license HTTP transport error: {0}")] LicenseTransport(String),
    #[error("invalid CENC subsample layout: {0}")] InvalidSubsample(String),
    #[error("Widevine CENC decrypt failed: {0}")] DecryptFailed(String),
}

impl From<WidevineError> for PlayerControlError {
    fn from(err: WidevineError) -> Self { Self { code: CommandErrorCode::DrmFailed, message: err.to_string() } }
}

impl From<WvError> for WidevineError {
    fn from(err: WvError) -> Self {
        match err {
            WvError::CdmNotFound(m) => Self::CdmLoad(m),
            WvError::CdmSymbolMissing => Self::CdmSymbolMissing("CreateCdmInstance".into()),
            WvError::NoSession => Self::SessionNotFound("no active CDM session".into()),
            WvError::LicenseRequired => Self::LicenseRequired("active session".into()),
            WvError::InvalidSubsample(m) => Self::InvalidSubsample(m),
            other => Self::DecryptFailed(other.to_string()),
        }
    }
}

pub trait LicenseHttpClient: Send + Sync {
    fn post_license(&self, url: &str, challenge: &[u8], headers: &[(String, String)]) -> Result<Vec<u8>, WidevineError>;
}

pub trait WidevineCdm: Send {
    fn create_session(&mut self) -> Result<String, WidevineError>;
    fn generate_challenge(&mut self, sid: &str, pssh: &[u8]) -> Result<LicenseChallenge, WidevineError>;
    fn update_license(&mut self, sid: &str, license: &[u8]) -> Result<(), WidevineError>;
    fn decrypt_cenc(&mut self, sid: &str, sample: &CencSample<'_>) -> Result<Vec<u8>, WidevineError>;
    fn close_session(&mut self, sid: &str) -> Result<(), WidevineError>;
}

pub fn acquire_license<C: WidevineCdm + ?Sized, H: LicenseHttpClient + ?Sized>(
    cdm: &mut C, http: &H, url: &str, pssh: &[u8], headers: &[(String, String)],
) -> Result<String, WidevineError> {
    let sid = cdm.create_session()?;
    let res = (|| {
        let ch = cdm.generate_challenge(&sid, pssh)?;
        let lic = http.post_license(url, &ch.payload, headers)?;
        cdm.update_license(&sid, &lic)?;
        Ok(sid.clone())
    })();
    if res.is_err() { let _ = cdm.close_session(&sid); }
    res
}

fn validate_subsamples(in_len: usize, subs: &[CencSubsample]) -> Result<(), WidevineError> {
    if subs.is_empty() { return Ok(()); }
    let mut total: usize = 0;
    for s in subs {
        total = total.checked_add(s.clear_bytes as usize).and_then(|v| v.checked_add(s.cipher_bytes as usize))
            .ok_or_else(|| WidevineError::InvalidSubsample("subsample sum overflow".into()))?;
    }
    if total != in_len { return Err(WidevineError::InvalidSubsample(format!("subsample sum {total} != {in_len}"))); }
    Ok(())
}

#[derive(Debug, Default)]
struct SessionState { closed: bool, has_license: bool, key: Option<[u8; 16]> }
#[derive(Debug, Default)]
struct SessionTable { next_id: u64, map: HashMap<String, SessionState> }

impl SessionTable {
    fn create(&mut self, prefix: &str) -> String {
        let id = format!("{prefix}-{}", self.next_id); self.next_id += 1;
        self.map.insert(id.clone(), SessionState::default()); id
    }
    fn open(&self, sid: &str) -> Result<&SessionState, WidevineError> {
        let s = self.map.get(sid).ok_or_else(|| WidevineError::SessionNotFound(sid.into()))?;
        if s.closed { Err(WidevineError::SessionClosed(sid.into())) } else { Ok(s) }
    }
    fn open_mut(&mut self, sid: &str) -> Result<&mut SessionState, WidevineError> {
        let s = self.map.get_mut(sid).ok_or_else(|| WidevineError::SessionNotFound(sid.into()))?;
        if s.closed { Err(WidevineError::SessionClosed(sid.into())) } else { Ok(s) }
    }
    fn close(&mut self, sid: &str) -> Result<(), WidevineError> {
        let s = self.map.get_mut(sid).ok_or_else(|| WidevineError::SessionNotFound(sid.into()))?;
        s.closed = true; s.has_license = false; s.key = None; Ok(())
    }
}

pub struct DlopenWidevineCdm { decrypter: WvDecrypter, cdm_path: PathBuf, sessions: SessionTable }
impl fmt::Debug for DlopenWidevineCdm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DlopenWidevineCdm").field("cdm_path", &self.cdm_path).finish()
    }
}
impl DlopenWidevineCdm {
    pub fn open(cdm_path: &Path) -> Result<Self, WidevineError> {
        Ok(Self { decrypter: WvDecrypter::open_widevine(cdm_path)?, cdm_path: cdm_path.to_path_buf(), sessions: SessionTable::default() })
    }
    pub fn from_env() -> Result<Self, WidevineError> {
        let p = std::env::var(WIDEVINE_CDM_PATH_ENV).ok().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| DEFAULT_WIDEVINE_CDM_PATH.into());
        Self::open(Path::new(&p))
    }
    pub fn cdm_path(&self) -> &Path { &self.cdm_path }
    pub fn has_loaded_cdm(&self) -> bool { self.decrypter.has_loaded_cdm() }
    fn sync_state(&mut self) -> Result<(), WidevineError> {
        let has_s = self.sessions.map.values().any(|s| !s.closed);
        let has_l = self.sessions.map.values().any(|s| !s.closed && s.has_license);
        Ok(self.decrypter.set_session_state(has_s, has_l)?)
    }
}
impl WidevineCdm for DlopenWidevineCdm {
    fn create_session(&mut self) -> Result<String, WidevineError> { let id = self.sessions.create("wv-session"); self.sync_state()?; Ok(id) }
    fn generate_challenge(&mut self, sid: &str, pssh: &[u8]) -> Result<LicenseChallenge, WidevineError> {
        self.sessions.open(sid)?;
        if pssh.is_empty() { return Err(WidevineError::InvalidPssh("empty PSSH".into())); }
        Ok(LicenseChallenge { session_id: sid.into(), payload: pssh.to_vec() })
    }
    fn update_license(&mut self, sid: &str, license: &[u8]) -> Result<(), WidevineError> {
        let s = self.sessions.open_mut(sid)?;
        if license.is_empty() { return Err(WidevineError::InvalidLicense("empty license".into())); }
        s.has_license = true; self.sync_state()
    }
    fn decrypt_cenc(&mut self, sid: &str, sample: &CencSample<'_>) -> Result<Vec<u8>, WidevineError> {
        if !self.sessions.open(sid)?.has_license { return Err(WidevineError::LicenseRequired(sid.into())); }
        validate_subsamples(sample.data.len(), sample.subsamples)?;
        Ok(self.decrypter.decrypt_cenc(sample.key_id, sample.iv, sample.data, sample.subsamples)?)
    }
    fn close_session(&mut self, sid: &str) -> Result<(), WidevineError> { self.sessions.close(sid)?; self.sync_state() }
}
impl Drop for DlopenWidevineCdm {
    fn drop(&mut self) { let _ = self.decrypter.set_session_state(false, false); self.sessions.map.clear(); }
}

#[derive(Debug, Default)]
pub struct FakeWidevineCdm { sessions: SessionTable }
impl FakeWidevineCdm {
    pub fn new() -> Self { Self::default() }
    pub fn active_session_count(&self) -> usize { self.sessions.map.values().filter(|s| !s.closed).count() }
    pub fn closed_session_count(&self) -> usize { self.sessions.map.values().filter(|s| s.closed).count() }
    pub fn encrypt_cenc_for_test(key: &[u8; 16], iv: &[u8], pt: &[u8], subs: &[CencSubsample]) -> Result<Vec<u8>, WidevineError> {
        xor_cenc(key, iv, pt, subs)
    }
}
fn xor_cenc(key: &[u8; 16], iv: &[u8], input: &[u8], subs: &[CencSubsample]) -> Result<Vec<u8>, WidevineError> {
    if iv.len() != 8 && iv.len() != 16 { return Err(WidevineError::DecryptFailed("IV must be 8 or 16 bytes".into())); }
    if input.is_empty() { return Err(WidevineError::DecryptFailed("input sample must not be empty".into())); }
    validate_subsamples(input.len(), subs)?;
    let (mut out, mut pos, mut ci) = (vec![0u8; input.len()], 0usize, 0usize);
    let ranges: Vec<(usize, usize)> = if subs.is_empty() { vec![(0, input.len())] }
        else { subs.iter().map(|s| (s.clear_bytes as usize, s.cipher_bytes as usize)).collect() };
    for (clear, cipher) in ranges {
        out[pos..pos + clear].copy_from_slice(&input[pos..pos + clear]); pos += clear;
        for j in 0..cipher {
            let mix = ((ci.wrapping_mul(131)) ^ (ci >> 4)) as u8;
            out[pos + j] = input[pos + j] ^ key[ci % 16] ^ iv[ci % iv.len()] ^ mix; ci += 1;
        }
        pos += cipher;
    }
    Ok(out)
}
impl WidevineCdm for FakeWidevineCdm {
    fn create_session(&mut self) -> Result<String, WidevineError> { Ok(self.sessions.create("fake-session")) }
    fn generate_challenge(&mut self, sid: &str, pssh: &[u8]) -> Result<LicenseChallenge, WidevineError> {
        self.sessions.open(sid)?;
        if pssh.is_empty() { return Err(WidevineError::InvalidPssh("empty PSSH".into())); }
        let mut payload = b"FAKE_WV_CHALLENGE:".to_vec(); payload.extend_from_slice(pssh);
        Ok(LicenseChallenge { session_id: sid.into(), payload })
    }
    fn update_license(&mut self, sid: &str, license: &[u8]) -> Result<(), WidevineError> {
        let s = self.sessions.open_mut(sid)?;
        if license.len() < 16 { return Err(WidevineError::InvalidLicense("license < 16 bytes".into())); }
        let mut key = [0u8; 16]; key.copy_from_slice(&license[license.len() - 16..]);
        if key.iter().all(|&b| b == 0) { return Err(WidevineError::InvalidLicense("all-zero key".into())); }
        s.key = Some(key); s.has_license = true; Ok(())
    }
    fn decrypt_cenc(&mut self, sid: &str, sample: &CencSample<'_>) -> Result<Vec<u8>, WidevineError> {
        let key = self.sessions.open(sid)?.key.ok_or_else(|| WidevineError::LicenseRequired(sid.into()))?;
        xor_cenc(&key, sample.iv, sample.data, sample.subsamples)
    }
    fn close_session(&mut self, sid: &str) -> Result<(), WidevineError> { self.sessions.close(sid) }
}
