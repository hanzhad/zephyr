//! SweetTV stream URL resolver backed by read-only V1 token storage.
use std::{collections::BTreeMap, fs, io::Write, path::PathBuf, process::{Command, Stdio}, sync::{Arc, Mutex}};
use contracts::provider::{MediaItem, MediaKind};
use crate::LiveStreamResolver;

const OPEN_STREAM_URL: &str = "https://api.sweet.tv/TvService/OpenStream.json";
const GET_LINK_URL: &str = "https://api.sweet.tv/MovieService/GetLink.json";
const TOKEN_REFRESH_URL: &str = "https://api.sweet.tv/AuthenticationService/Token.json";
const DEFAULT_TOKENS_PATH: &str = "/var/lib/zephyr/tokens.json";
const TOKENS_ENV_VAR: &str = "ZEPHYR_V1_TOKENS_PATH";
const SWEETTV_DEVICE_HEADER: &str = "x-device: 1;22;0;2;0.1.13";

/// Injectable JSON POST transport used by [`SweetTvStreamResolver`].
pub trait SweetTvHttpPost: Send + Sync {
    fn post_json(&self, url: &str, body_json: &str, bearer: Option<&str>) -> Result<(u16, String), String>;
}

/// Default `curl` transport passing auth headers and JSON payload via stdin config.
struct CurlSweetTvHttpPost;
impl SweetTvHttpPost for CurlSweetTvHttpPost {
    fn post_json(&self, url: &str, body_json: &str, bearer: Option<&str>) -> Result<(u16, String), String> {
        let mut child = Command::new("curl")
            .args(["-sS", "--max-time", "8", "-w", "\n%{http_code}", "--config", "-"])
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
            .spawn().map_err(|e| format!("failed to spawn curl: {e}"))?;
        let mut cfg = format!(
            "url = \"{}\"\nrequest = \"POST\"\nheader = \"{SWEETTV_DEVICE_HEADER}\"\nheader = \"origin: https://sweet.tv\"\nheader = \"referer: https://sweet.tv/\"\nheader = \"content-type: application/json\"\ndata-raw = \"{}\"\n",
            escape_str(url, false), escape_str(body_json, false)
        );
        if let Some(token) = bearer { cfg.push_str(&format!("header = \"Authorization: Bearer {}\"\n", escape_str(token, false))); }
        if let Some(mut stdin) = child.stdin.take() { stdin.write_all(cfg.as_bytes()).map_err(|e| format!("curl stdin write failed: {e}"))?; }
        let out = child.wait_with_output().map_err(|e| format!("curl wait failed: {e}"))?;
        if !out.status.success() { return Err(format!("curl failed with status {}", out.status)); }
        let text = String::from_utf8_lossy(&out.stdout);
        let (body, code_str) = text.rsplit_once('\n').ok_or_else(|| "missing HTTP status from curl".to_owned())?;
        Ok((code_str.trim().parse::<u16>().map_err(|_| "invalid HTTP status from curl".to_owned())?, body.to_owned()))
    }
}

#[derive(Clone)]
struct TokenPair { access_token: String, refresh_token: Option<String> }

/// Resolves SweetTV live channel and VOD movie stream URLs using read-only V1 tokens.
pub struct SweetTvStreamResolver { tokens_path: Option<PathBuf>, transport: Arc<dyn SweetTvHttpPost>, tokens: Mutex<Option<TokenPair>> }

pub(crate) fn default_tokens_path() -> PathBuf {
    std::env::var_os(TOKENS_ENV_VAR).filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| PathBuf::from(DEFAULT_TOKENS_PATH))
}

impl SweetTvStreamResolver {
    /// Creates a resolver with an explicit token file path and HTTP POST transport.
    pub fn with_transport(tokens_path: Option<PathBuf>, transport: Arc<dyn SweetTvHttpPost>) -> Self {
        Self { tokens_path, transport, tokens: Mutex::new(None) }
    }
    /// Creates a resolver using `ZEPHYR_V1_TOKENS_PATH` or `/var/lib/zephyr/tokens.json`.
    pub fn from_default_env() -> Self { Self::with_transport(Some(default_tokens_path()), Arc::new(CurlSweetTvHttpPost)) }
    fn load_tokens(&self) -> Result<TokenPair, String> {
        let mut guard = self.tokens.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(pair) = guard.as_ref() { return Ok(pair.clone()); }
        let path = self.tokens_path.as_ref().ok_or_else(|| "tokens path is not configured".to_owned())?;
        let raw = fs::read_to_string(path).map_err(|e| format!("failed to read tokens file: {e}"))?;
        let json = parse_json(&raw)?;
        let access = non_empty_str(&json, &["tokens", "sweettv", "access_token"]).ok_or_else(|| "missing sweettv access_token".to_owned())?;
        let pair = TokenPair { access_token: access, refresh_token: non_empty_str(&json, &["tokens", "sweettv", "refresh_token"]) };
        *guard = Some(pair.clone());
        Ok(pair)
    }
    fn refresh_in_ram(&self, refresh_token: &str) -> Result<TokenPair, String> {
        let body = format!(r#"{{"refresh_token":"{}"}}"#, escape_str(refresh_token, true));
        let (status, resp) = self.transport.post_json(TOKEN_REFRESH_URL, &body, None)?;
        if status != 200 { return Err(format!("token refresh returned HTTP {status}")); }
        let json = parse_json(&resp)?;
        let access = non_empty_str(&json, &["access_token"]).ok_or_else(|| "refresh response missing access_token".to_owned())?;
        let pair = TokenPair { access_token: access, refresh_token: non_empty_str(&json, &["refresh_token"]).or_else(|| Some(refresh_token.to_owned())) };
        *self.tokens.lock().unwrap_or_else(|e| e.into_inner()) = Some(pair.clone());
        Ok(pair)
    }
}

impl LiveStreamResolver for SweetTvStreamResolver {
    fn resolve_item(&self, item: &MediaItem) -> Result<String, String> {
        let id = item.id.parse::<i64>().map_err(|_| "media item id must be numeric".to_owned())?;
        let (url, body) = match item.kind {
            MediaKind::LiveChannel => (OPEN_STREAM_URL, format!(r#"{{"channel_id":{id},"accept_scheme":["HTTP_HLS","HTTP_DASH"],"multistream":true}}"#)),
            MediaKind::Movie => (GET_LINK_URL, format!(r#"{{"movie_id":{id},"owner_id":0,"video_quality_id":2,"audio_track":-1,"preferred_link_type":0,"subtitle":"all"}}"#)),
            other => return Err(format!("unsupported media kind: {other:?}")),
        };
        let tokens = self.load_tokens()?;
        let (status, resp) = self.transport.post_json(url, &body, Some(&tokens.access_token))?;
        if status == 200 { return extract_stream_url(&resp); }
        if status == 401 {
            let rt = tokens.refresh_token.as_deref().ok_or_else(|| "HTTP 401 and no refresh_token".to_owned())?;
            let fresh = self.refresh_in_ram(rt)?;
            let (retry_status, retry_resp) = self.transport.post_json(url, &body, Some(&fresh.access_token))?;
            if retry_status == 200 { return extract_stream_url(&retry_resp); }
            return Err(format!("stream resolve retry returned HTTP {retry_status}"));
        }
        Err(format!("stream resolve returned HTTP {status}"))
    }
}

fn extract_stream_url(raw: &str) -> Result<String, String> {
    let json = parse_json(raw)?;
    let candidate = if let Some(stream) = json_get(&json, &["http_stream"]) {
        let path = non_empty_str(stream, &["url"]).ok_or_else(|| "empty http_stream.url".to_owned())?;
        if has_http_scheme(&path) { path } else {
            let host = non_empty_str(stream, &["host", "address"]).ok_or_else(|| "empty http_stream.host.address".to_owned())?;
            let norm = host.trim_end_matches('/');
            let base = if has_http_scheme(norm) { norm.to_owned() } else { format!("https://{norm}") };
            if path.starts_with('/') { format!("{base}{path}") } else { format!("{base}/{path}") }
        }
    } else { non_empty_str(&json, &["url"]).ok_or_else(|| "missing stream url".to_owned())? };
    if !has_http_scheme(&candidate) { return Err("disallowed stream url scheme".to_owned()); }
    Ok(candidate)
}

fn has_http_scheme(url: &str) -> bool { url.starts_with("https://") || url.starts_with("http://") }
fn escape_str(s: &str, json_ctrl: bool) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"), '"' => out.push_str("\\\""), '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"), '\t' => out.push_str("\\t"),
            c if json_ctrl && c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

enum Json { Obj(BTreeMap<String, Json>), Str(String), Other }
fn json_get<'a>(v: &'a Json, path: &[&str]) -> Option<&'a Json> {
    let mut cur = v;
    for &k in path { match cur { Json::Obj(m) => cur = m.get(k)?, _ => return None } }
    Some(cur)
}
fn non_empty_str(v: &Json, path: &[&str]) -> Option<String> {
    match json_get(v, path)? { Json::Str(s) if !s.is_empty() => Some(s.clone()), _ => None }
}
fn parse_json(input: &str) -> Result<Json, String> {
    let mut p = Parser { b: input.as_bytes(), i: 0 };
    let v = p.val()?; p.ws();
    if p.i != p.b.len() { return Err("trailing JSON characters".to_owned()); }
    Ok(v)
}
struct Parser<'a> { b: &'a [u8], i: usize }
impl Parser<'_> {
    fn ws(&mut self) { while matches!(self.b.get(self.i), Some(b' ' | b'\t' | b'\n' | b'\r')) { self.i += 1; } }
    fn peek(&self) -> Option<u8> { self.b.get(self.i).copied() }
    fn val(&mut self) -> Result<Json, String> {
        self.ws();
        match self.peek() {
            Some(b'{') => self.obj(), Some(b'[') => self.arr(), Some(b'"') => Ok(Json::Str(self.str()?)),
            Some(b't') => { self.lit(b"true")?; Ok(Json::Other) } Some(b'f') => { self.lit(b"false")?; Ok(Json::Other) }
            Some(b'n') => { self.lit(b"null")?; Ok(Json::Other) } Some(b'-' | b'0'..=b'9') => { self.num()?; Ok(Json::Other) }
            _ => Err("invalid JSON value".to_owned()),
        }
    }
    fn lit(&mut self, exp: &[u8]) -> Result<(), String> {
        if self.b[self.i..].starts_with(exp) { self.i += exp.len(); Ok(()) } else { Err("invalid JSON literal".to_owned()) }
    }
    fn num(&mut self) -> Result<(), String> {
        let s = self.i;
        while matches!(self.peek(), Some(b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')) { self.i += 1; }
        if self.i == s { Err("invalid JSON number".to_owned()) } else { Ok(()) }
    }
    fn obj(&mut self) -> Result<Json, String> {
        self.i += 1; self.ws(); let mut m = BTreeMap::new();
        if self.peek() == Some(b'}') { self.i += 1; return Ok(Json::Obj(m)); }
        loop {
            self.ws(); if self.peek() != Some(b'"') { return Err("expected JSON key".to_owned()); }
            let k = self.str()?; self.ws();
            if self.peek() != Some(b':') { return Err("expected colon".to_owned()); } self.i += 1;
            m.insert(k, self.val()?); self.ws();
            match self.peek() { Some(b',') => self.i += 1, Some(b'}') => { self.i += 1; return Ok(Json::Obj(m)); } _ => return Err("unterminated object".to_owned()) }
        }
    }
    fn arr(&mut self) -> Result<Json, String> {
        self.i += 1; self.ws();
        if self.peek() == Some(b']') { self.i += 1; return Ok(Json::Other); }
        loop {
            let _ = self.val()?; self.ws();
            match self.peek() { Some(b',') => self.i += 1, Some(b']') => { self.i += 1; return Ok(Json::Other); } _ => return Err("unterminated array".to_owned()) }
        }
    }
    fn str(&mut self) -> Result<String, String> {
        self.i += 1; let mut out = Vec::new();
        while let Some(&c) = self.b.get(self.i) {
            self.i += 1;
            match c {
                b'"' => return String::from_utf8(out).map_err(|_| "invalid utf8".to_owned()),
                b'\\' => {
                    let e = *self.b.get(self.i).ok_or_else(|| "unterminated escape".to_owned())?; self.i += 1;
                    match e {
                        b'"' | b'\\' | b'/' => out.push(e),
                        b'n' => out.push(b'\n'), b'r' => out.push(b'\r'), b't' => out.push(b'\t'), b'b' => out.push(0x08), b'f' => out.push(0x0c),
                        b'u' => {
                            let h = std::str::from_utf8(self.b.get(self.i..self.i+4).ok_or_else(|| "short unicode".to_owned())?).map_err(|_| "bad unicode".to_owned())?;
                            self.i += 4; let ch = char::from_u32(u32::from_str_radix(h, 16).map_err(|_| "bad hex".to_owned())?).ok_or_else(|| "invalid codepoint".to_owned())?;
                            let mut buf = [0u8; 4]; out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                        }
                        _ => return Err("invalid escape".to_owned()),
                    }
                }
                c if c < 0x20 => return Err("control char in string".to_owned()), _ => out.push(c),
            }
        }
        Err("unterminated string".to_owned())
    }
}
