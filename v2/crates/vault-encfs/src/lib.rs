//! Encrypted filesystem-backed scoped secret vault implementing
//! [`contracts::data::ScopedSecretVault`].
//!
//! Secrets are serialized into a length-prefixed binary map and encrypted with
//! RFC 8439 ChaCha20-Poly1305 using a fresh 96-bit nonce per write. The header
//! (magic, version, and nonce) is authenticated as AAD. Plaintext secret bytes
//! and key/scope names never touch disk.

#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use contracts::data::{DataError, ScopedSecretVault, SecretValue};

mod hardening;
pub use hardening::ImportReport;

const VAULT_FILE_NAME: &str = "vault.enc";
const MAGIC: &[u8; 4] = b"ZPV1";
const FORMAT_VERSION: u8 = 1;
const NONCE_LEN: usize = 12;
const HEADER_LEN: usize = MAGIC.len() + 1 + NONCE_LEN;
const TAG_LEN: usize = 16;

type SecretMap = HashMap<(String, String), String>;

/// Thread-safe encrypted filesystem [`ScopedSecretVault`] backed by a single
/// AEAD-authenticated file (`vault.enc`) inside the configured directory.
pub struct EncfsVault {
    path: PathBuf,
    key: [u8; 32],
    inner: Mutex<SecretMap>,
}

impl EncfsVault {
    /// Creates `dir` if missing and opens or initializes the encrypted vault
    /// using the supplied 32-byte key.
    ///
    /// Fails closed with [`DataError::Storage`] if an existing vault file is
    /// truncated, malformed, or fails authentication with `key`.
    pub fn open(dir: impl AsRef<Path>, key: [u8; 32]) -> Result<Self, DataError> {
        let dir = dir.as_ref();
        fs::create_dir_all(dir).map_err(|e| storage_err(format!("create vault dir: {e}")))?;
        let path = dir.join(VAULT_FILE_NAME);
        let secrets = if path.exists() {
            let raw = fs::read(&path).map_err(|e| storage_err(format!("read vault file: {e}")))?;
            decode_map(&open_aead(&key, &raw)?)?
        } else {
            HashMap::new()
        };
        Ok(Self { path, key, inner: Mutex::new(secrets) })
    }

    fn lock_inner(&self) -> Result<MutexGuard<'_, SecretMap>, DataError> {
        self.inner.lock().map_err(|_| storage_err("vault state lock poisoned"))
    }

    fn persist(&self, map: &SecretMap) -> Result<(), DataError> {
        let plaintext = encode_map(map)?;
        let frame = seal_aead(&self.key, &next_nonce()?, &plaintext);
        static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);
        let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = self.path.parent().unwrap_or_else(|| Path::new("."));
        let tmp_path = dir.join(format!(".{VAULT_FILE_NAME}.tmp.{}.{seq}", std::process::id()));

        let res = (|| -> std::io::Result<()> {
            let mut opts = OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            let mut file = opts.open(&tmp_path)?;
            file.write_all(&frame)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&tmp_path, &self.path)
        })();
        if let Err(err) = res {
            let _ = fs::remove_file(&tmp_path);
            return Err(storage_err(format!("persist vault file: {err}")));
        }
        Ok(())
    }
}

impl Drop for EncfsVault {
    fn drop(&mut self) {
        hardening::zeroize_bytes(&mut self.key);
    }
}

impl fmt::Debug for EncfsVault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let entry_count = self.inner.lock().map(|m| m.len()).unwrap_or(0);
        f.debug_struct("EncfsVault")
            .field("path", &self.path)
            .field("entry_count", &entry_count)
            .finish()
    }
}

impl ScopedSecretVault for EncfsVault {
    fn get_secret(&self, scope: &str, key: &str) -> Result<Option<SecretValue>, DataError> {
        let map = self.lock_inner()?;
        Ok(map.get(&(scope.to_owned(), key.to_owned())).map(|v| SecretValue::new(v.clone())))
    }

    fn put_secret(&self, scope: &str, key: &str, value: SecretValue) -> Result<(), DataError> {
        let mut map = self.lock_inner()?;
        let map_key = (scope.to_owned(), key.to_owned());
        let previous = map.insert(map_key.clone(), value.expose().to_owned());
        if let Err(err) = self.persist(&map) {
            match previous {
                Some(old) => { map.insert(map_key, old); }
                None => { map.remove(&map_key); }
            }
            return Err(err);
        }
        Ok(())
    }

    fn delete_secret(&self, scope: &str, key: &str) -> Result<(), DataError> {
        let mut map = self.lock_inner()?;
        let map_key = (scope.to_owned(), key.to_owned());
        let Some(previous) = map.remove(&map_key) else { return Ok(()) };
        if let Err(err) = self.persist(&map) {
            map.insert(map_key, previous);
            return Err(err);
        }
        Ok(())
    }
}

pub(crate) fn storage_err(message: impl Into<String>) -> DataError {
    DataError::Storage { message: message.into() }
}

fn encode_map(map: &SecretMap) -> Result<Vec<u8>, DataError> {
    let mut entries: Vec<(&str, &str, &str)> =
        map.iter().map(|((s, k), v)| (s.as_str(), k.as_str(), v.as_str())).collect();
    entries.sort_unstable();
    let count = u32::try_from(entries.len()).map_err(|_| storage_err("vault entry count overflow"))?;
    let mut out = Vec::with_capacity(4 + entries.len() * 24);
    out.extend_from_slice(&count.to_le_bytes());
    for (scope, key, val) in entries {
        for field in [scope.as_bytes(), key.as_bytes(), val.as_bytes()] {
            let len = u32::try_from(field.len()).map_err(|_| storage_err("vault field overflow"))?;
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(field);
        }
    }
    Ok(out)
}

fn decode_map(data: &[u8]) -> Result<SecretMap, DataError> {
    let mut pos = 0usize;
    let count = read_u32(data, &mut pos)? as usize;
    let mut map = HashMap::new();
    for _ in 0..count {
        let scope = read_string(data, &mut pos)?;
        let key = read_string(data, &mut pos)?;
        let val = read_string(data, &mut pos)?;
        map.insert((scope, key), val);
    }
    if pos != data.len() {
        return Err(storage_err("trailing bytes in decrypted vault payload"));
    }
    Ok(map)
}

fn read_u32(data: &[u8], pos: &mut usize) -> Result<u32, DataError> {
    let end = pos.checked_add(4).filter(|&e| e <= data.len())
        .ok_or_else(|| storage_err("truncated vault payload"))?;
    let val = u32::from_le_bytes([data[*pos], data[*pos + 1], data[*pos + 2], data[*pos + 3]]);
    *pos = end;
    Ok(val)
}

fn read_string(data: &[u8], pos: &mut usize) -> Result<String, DataError> {
    let len = read_u32(data, pos)? as usize;
    let end = pos.checked_add(len).filter(|&e| e <= data.len())
        .ok_or_else(|| storage_err("truncated vault field"))?;
    let s = std::str::from_utf8(&data[*pos..end])
        .map_err(|_| storage_err("invalid UTF-8 in vault payload"))?
        .to_owned();
    *pos = end;
    Ok(s)
}

fn next_nonce() -> Result<[u8; NONCE_LEN], DataError> {
    let mut f = File::open("/dev/urandom")
        .map_err(|e| storage_err(format!("open /dev/urandom for nonce: {e}")))?;
    next_nonce_from(&mut f)
}

fn next_nonce_from(reader: &mut impl Read) -> Result<[u8; NONCE_LEN], DataError> {
    let mut nonce = [0u8; NONCE_LEN];
    reader
        .read_exact(&mut nonce)
        .map_err(|e| storage_err(format!("read nonce entropy: {e}")))?;
    Ok(nonce)
}

// --- RFC 8439 ChaCha20-Poly1305 AEAD ---

fn seal_aead(key: &[u8; 32], nonce: &[u8; NONCE_LEN], plaintext: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER_LEN + plaintext.len() + TAG_LEN);
    out.extend_from_slice(MAGIC);
    out.push(FORMAT_VERSION);
    out.extend_from_slice(nonce);
    let poly_key = chacha20_block(key, 0, nonce);
    let mut ct = plaintext.to_vec();
    chacha20_xor(key, 1, nonce, &mut ct);
    let tag = compute_aead_tag(&poly_key[..32], &out[..HEADER_LEN], &ct);
    out.extend_from_slice(&ct);
    out.extend_from_slice(&tag);
    out
}

fn open_aead(key: &[u8; 32], frame: &[u8]) -> Result<Vec<u8>, DataError> {
    if frame.len() < HEADER_LEN + TAG_LEN {
        return Err(storage_err("vault file is truncated"));
    }
    if &frame[..4] != MAGIC || frame[4] != FORMAT_VERSION {
        return Err(storage_err("invalid vault header"));
    }
    let aad = &frame[..HEADER_LEN];
    let mut nonce = [0u8; NONCE_LEN];
    nonce.copy_from_slice(&frame[5..HEADER_LEN]);
    let ct_end = frame.len() - TAG_LEN;
    let (ct, stored_tag) = (&frame[HEADER_LEN..ct_end], &frame[ct_end..]);
    let poly_key = chacha20_block(key, 0, &nonce);
    let expected = compute_aead_tag(&poly_key[..32], aad, ct);
    let diff = expected.iter().zip(stored_tag.iter()).fold(0u8, |acc, (a, b)| acc | (a ^ b));
    if diff != 0 {
        return Err(storage_err("vault authentication failed"));
    }
    let mut pt = ct.to_vec();
    chacha20_xor(key, 1, &nonce, &mut pt);
    Ok(pt)
}

fn chacha20_xor(key: &[u8; 32], mut counter: u32, nonce: &[u8; NONCE_LEN], data: &mut [u8]) {
    for chunk in data.chunks_mut(64) {
        let stream = chacha20_block(key, counter, nonce);
        for (byte, ks) in chunk.iter_mut().zip(stream.iter()) {
            *byte ^= *ks;
        }
        counter = counter.wrapping_add(1);
    }
}

fn chacha20_block(key: &[u8; 32], counter: u32, nonce: &[u8; NONCE_LEN]) -> [u8; 64] {
    let mut s = [
        0x6170_7865u32, 0x3320_646e, 0x7962_2d32, 0x6b20_6574,
        le_u32(&key[0..4]), le_u32(&key[4..8]), le_u32(&key[8..12]), le_u32(&key[12..16]),
        le_u32(&key[16..20]), le_u32(&key[20..24]), le_u32(&key[24..28]), le_u32(&key[28..32]),
        counter, le_u32(&nonce[0..4]), le_u32(&nonce[4..8]), le_u32(&nonce[8..12]),
    ];
    let init = s;
    for _ in 0..10 {
        qr(&mut s, 0, 4, 8, 12); qr(&mut s, 1, 5, 9, 13);
        qr(&mut s, 2, 6, 10, 14); qr(&mut s, 3, 7, 11, 15);
        qr(&mut s, 0, 5, 10, 15); qr(&mut s, 1, 6, 11, 12);
        qr(&mut s, 2, 7, 8, 13); qr(&mut s, 3, 4, 9, 14);
    }
    let mut out = [0u8; 64];
    for i in 0..16 {
        out[i * 4..i * 4 + 4].copy_from_slice(&s[i].wrapping_add(init[i]).to_le_bytes());
    }
    out
}

#[inline]
fn qr(s: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
    s[a] = s[a].wrapping_add(s[b]); s[d] = (s[d] ^ s[a]).rotate_left(16);
    s[c] = s[c].wrapping_add(s[d]); s[b] = (s[b] ^ s[c]).rotate_left(12);
    s[a] = s[a].wrapping_add(s[b]); s[d] = (s[d] ^ s[a]).rotate_left(8);
    s[c] = s[c].wrapping_add(s[d]); s[b] = (s[b] ^ s[c]).rotate_left(7);
}

fn compute_aead_tag(key: &[u8], aad: &[u8], ciphertext: &[u8]) -> [u8; TAG_LEN] {
    let mut mac = Poly1305::new(key);
    mac.update_padded(aad);
    mac.update_padded(ciphertext);
    let mut lens = [0u8; 16];
    lens[..8].copy_from_slice(&(aad.len() as u64).to_le_bytes());
    lens[8..].copy_from_slice(&(ciphertext.len() as u64).to_le_bytes());
    mac.block(&lens);
    mac.finalize()
}

struct Poly1305 { r: [u64; 5], s: [u32; 4], h: [u64; 5] }

impl Poly1305 {
    fn new(key: &[u8]) -> Self {
        let r = [
            u64::from(le_u32(&key[0..4]) & 0x03ff_ffff),
            u64::from((le_u32(&key[3..7]) >> 2) & 0x03ff_ff03),
            u64::from((le_u32(&key[6..10]) >> 4) & 0x03ff_c0ff),
            u64::from((le_u32(&key[9..13]) >> 6) & 0x03f0_3fff),
            u64::from((le_u32(&key[12..16]) >> 8) & 0x000f_ffff),
        ];
        let s = [le_u32(&key[16..20]), le_u32(&key[20..24]), le_u32(&key[24..28]), le_u32(&key[28..32])];
        Self { r, s, h: [0; 5] }
    }

    fn update_padded(&mut self, data: &[u8]) {
        for chunk in data.chunks(16) {
            let mut buf = [0u8; 16];
            buf[..chunk.len()].copy_from_slice(chunk);
            self.block(&buf);
        }
    }

    fn block(&mut self, b: &[u8; 16]) {
        let [r0, r1, r2, r3, r4] = self.r;
        let (s1, s2, s3, s4) = (r1 * 5, r2 * 5, r3 * 5, r4 * 5);
        let h0 = self.h[0] + u64::from(le_u32(&b[0..4]) & 0x03ff_ffff);
        let h1 = self.h[1] + u64::from((le_u32(&b[3..7]) >> 2) & 0x03ff_ffff);
        let h2 = self.h[2] + u64::from((le_u32(&b[6..10]) >> 4) & 0x03ff_ffff);
        let h3 = self.h[3] + u64::from((le_u32(&b[9..13]) >> 6) & 0x03ff_ffff);
        let h4 = self.h[4] + u64::from(le_u32(&b[12..16]) >> 8) + (1 << 24);
        let d0 = h0 * r0 + h1 * s4 + h2 * s3 + h3 * s2 + h4 * s1;
        let mut d1 = h0 * r1 + h1 * r0 + h2 * s4 + h3 * s3 + h4 * s2;
        let mut d2 = h0 * r2 + h1 * r1 + h2 * r0 + h3 * s4 + h4 * s3;
        let mut d3 = h0 * r3 + h1 * r2 + h2 * r1 + h3 * r0 + h4 * s4;
        let mut d4 = h0 * r4 + h1 * r3 + h2 * r2 + h3 * r1 + h4 * r0;
        let mut nh0 = d0 & 0x03ff_ffff; d1 += d0 >> 26;
        let mut nh1 = d1 & 0x03ff_ffff; d2 += d1 >> 26;
        let nh2 = d2 & 0x03ff_ffff; d3 += d2 >> 26;
        let nh3 = d3 & 0x03ff_ffff; d4 += d3 >> 26;
        let nh4 = d4 & 0x03ff_ffff; nh0 += (d4 >> 26) * 5;
        nh1 += nh0 >> 26; nh0 &= 0x03ff_ffff;
        self.h = [nh0, nh1, nh2, nh3, nh4];
    }

    fn finalize(self) -> [u8; TAG_LEN] {
        let [mut h0, mut h1, mut h2, mut h3, mut h4] = self.h;
        let mut c = h1 >> 26; h1 &= 0x03ff_ffff; h2 += c;
        c = h2 >> 26; h2 &= 0x03ff_ffff; h3 += c;
        c = h3 >> 26; h3 &= 0x03ff_ffff; h4 += c;
        c = h4 >> 26; h4 &= 0x03ff_ffff; h0 += c * 5;
        c = h0 >> 26; h0 &= 0x03ff_ffff; h1 += c;

        let mut g0 = h0.wrapping_add(5); c = g0 >> 26; g0 &= 0x03ff_ffff;
        let mut g1 = h1.wrapping_add(c); c = g1 >> 26; g1 &= 0x03ff_ffff;
        let mut g2 = h2.wrapping_add(c); c = g2 >> 26; g2 &= 0x03ff_ffff;
        let mut g3 = h3.wrapping_add(c); c = g3 >> 26; g3 &= 0x03ff_ffff;
        let g4 = h4.wrapping_add(c).wrapping_sub(1 << 26);

        let mask = (g4 >> 63).wrapping_sub(1);
        let nmask = !mask;
        h0 = (h0 & nmask) | (g0 & mask);
        h1 = (h1 & nmask) | (g1 & mask);
        h2 = (h2 & nmask) | (g2 & mask);
        h3 = (h3 & nmask) | (g3 & mask);
        h4 = (h4 & nmask) | (g4 & mask);

        let f = [
            (h0 | (h1 << 26)) as u32,
            ((h1 >> 6) | (h2 << 20)) as u32,
            ((h2 >> 12) | (h3 << 14)) as u32,
            ((h3 >> 18) | (h4 << 8)) as u32,
        ];
        let mut tag = [0u8; TAG_LEN];
        let mut carry = 0u64;
        for i in 0..4 {
            let sum = u64::from(f[i]) + u64::from(self.s[i]) + carry;
            tag[i * 4..i * 4 + 4].copy_from_slice(&(sum as u32).to_le_bytes());
            carry = sum >> 32;
        }
        tag
    }
}

#[inline]
fn le_u32(b: &[u8]) -> u32 { u32::from_le_bytes([b[0], b[1], b[2], b[3]]) }

#[cfg(test)]
mod tests {
    use super::*;

    struct FailingReader;

    impl Read for FailingReader {
        fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::new(
                std::io::ErrorKind::Other,
                "simulated entropy failure",
            ))
        }
    }

    #[test]
    fn next_nonce_from_fails_closed_on_read_error() {
        let err = next_nonce_from(&mut FailingReader).expect_err("must fail on reader error");
        assert!(matches!(err, DataError::Storage { .. }), "unexpected error: {err:?}");
    }
}
