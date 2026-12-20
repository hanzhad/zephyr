use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tvos_protocol::LocaleCode;

use crate::error::ServiceError;
use crate::service::{SweetClientError, SweetHttpClient};
use crate::store::SweetStore;

const API_BASE: &str = "https://api.sweet.tv/";
const USER_AGENT: &str =
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0 Safari/537.36";
const X_DEVICE: &str = "1;22;0;2;0.1.13";

/// Default HTTP headers for SWEET.TV HLS/DASH stream playback in `mpv`.
pub fn sweettv_stream_headers() -> Vec<(String, String)> {
    vec![
        ("User-Agent".to_owned(), USER_AGENT.to_owned()),
        ("Origin".to_owned(), "https://sweet.tv".to_owned()),
        ("Referer".to_owned(), "https://sweet.tv/".to_owned()),
    ]
}

#[derive(Debug, Default)]
struct CachedTokens {
    bearer: Option<String>,
    refresh_token: Option<String>,
}

/// Live `SweetHttpClient` talking directly to `https://api.sweet.tv/`.
/// Reads bearer/refresh tokens on demand from `settings.xml` or `SWEETTV_BEARER` env var,
/// refreshes expired access tokens in RAM via `AuthenticationService/Token.json`,
/// and never logs or persists tokens.
#[derive(Debug, Clone)]
pub struct LiveSweetHttpClient {
    settings_xml: Option<PathBuf>,
    tokens: Arc<Mutex<CachedTokens>>,
    refresh_lock: Arc<Mutex<()>>,
}

impl LiveSweetHttpClient {
    pub fn new(settings_xml: Option<PathBuf>) -> Self {
        Self {
            settings_xml,
            tokens: Arc::new(Mutex::new(CachedTokens::default())),
            refresh_lock: Arc::new(Mutex::new(())),
        }
    }

    fn read_settings_xml(&self) -> Option<String> {
        self.settings_xml
            .as_ref()
            .and_then(|path| fs::read_to_string(path).ok())
    }

    fn read_bearer(&self) -> Option<String> {
        if let Ok(guard) = self.tokens.lock()
            && let Some(cached) = &guard.bearer
        {
            return Some(cached.clone());
        }
        if let Some(xml) = self.read_settings_xml()
            && let Some(token) = parse_bearer_from_settings_xml(&xml)
        {
            return Some(token);
        }
        std::env::var("SWEETTV_BEARER")
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
    }

    fn read_refresh_token(&self, xml: Option<&str>) -> Option<String> {
        if let Ok(guard) = self.tokens.lock()
            && let Some(rt) = &guard.refresh_token
        {
            return Some(rt.clone());
        }
        xml.and_then(|doc| parse_setting_from_settings_xml(doc, &["refresh_token"]))
            .or_else(|| {
                std::env::var("SWEETTV_REFRESH_TOKEN")
                    .ok()
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
            })
    }

    /// Serializes concurrent 401 refresh calls so rotating refresh tokens never race.
    fn try_refresh_bearer_coalesced(
        &self,
        failed_bearer: Option<&str>,
        lang: LocaleCode,
    ) -> Option<String> {
        self.try_refresh_bearer_with(failed_bearer, || self.execute_token_refresh(lang))
    }

    fn try_refresh_bearer_with<F>(
        &self,
        failed_bearer: Option<&str>,
        refresh_fn: F,
    ) -> Option<String>
    where
        F: FnOnce() -> Option<(String, Option<String>)>,
    {
        let _refresh_guard = self.refresh_lock.lock().ok()?;
        // Double-check: another thread may have already refreshed while we waited.
        if let Ok(guard) = self.tokens.lock()
            && let Some(ref current) = guard.bearer
            && Some(current.as_str()) != failed_bearer
        {
            return Some(current.clone());
        }

        let (new_bearer, rotated_rt) = refresh_fn()?;
        if let Ok(mut guard) = self.tokens.lock() {
            guard.bearer = Some(new_bearer.clone());
            if let Some(rt) = rotated_rt {
                guard.refresh_token = Some(rt);
            }
        }
        Some(new_bearer)
    }

    fn execute_token_refresh(&self, lang: LocaleCode) -> Option<(String, Option<String>)> {
        let xml = self.read_settings_xml();
        let refresh_token = self.read_refresh_token(xml.as_deref())?;
        let uuid = xml
            .as_deref()
            .and_then(|doc| parse_setting_from_settings_xml(doc, &["uuid", "guid"]))
            .unwrap_or_else(|| "00000000-0000-4000-8000-000000000001".to_owned());
        let mac = xml
            .as_deref()
            .and_then(|doc| parse_setting_from_settings_xml(doc, &["mac"]))
            .unwrap_or_else(|| "00:00:00:00:00:00".to_owned());

        let req = json!({
            "device": {
                "type": "DT_Web_Browser",
                "application": { "type": "AT_SWEET_TV_Player" },
                "model": USER_AGENT,
                "firmware": { "versionCode": 1, "versionString": "4.3.26" },
                "supported_drm": { "widevine_modular": true },
                "screen_info": { "aspectRatio": 6, "width": 1920, "height": 1080 },
                "mac": mac,
                "guid": uuid
            },
            "refresh_token": refresh_token
        });

        let (status, parsed) = self
            .execute_post("AuthenticationService/Token.json", &req, lang, None)
            .ok()?;
        if status >= 400 {
            return None;
        }
        let access_token = parsed
            .get("access_token")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())?;
        let new_bearer = format!("Bearer {access_token}");
        let rotated_rt = parsed
            .get("refresh_token")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "None")
            .map(str::to_owned);
        Some((new_bearer, rotated_rt))
    }

    fn execute_post(
        &self,
        method: &str,
        body: &Value,
        lang: LocaleCode,
        bearer: Option<&str>,
    ) -> Result<(u16, Value), SweetClientError> {
        let url = format!("{API_BASE}{}", method.trim_start_matches('/'));
        let lang_code = match lang {
            LocaleCode::Ru => "ru",
            LocaleCode::Uk => "uk",
            LocaleCode::En => "en",
        };
        let payload = serde_json::to_vec(body)
            .map_err(|e| SweetClientError::Format(format!("encode request JSON: {e}")))?;

        let mut cmd = Command::new("curl");
        cmd.arg("-sS")
            .arg("--max-time")
            .arg("8")
            .arg("-w")
            .arg("\n%{http_code}")
            .arg("-X")
            .arg("POST")
            .arg("-H")
            .arg(format!("user-agent: {USER_AGENT}"))
            .arg("-H")
            .arg(format!("x-device: {X_DEVICE}"))
            .arg("-H")
            .arg("origin: https://sweet.tv")
            .arg("-H")
            .arg("referer: https://sweet.tv/")
            .arg("-H")
            .arg("content-type: application/json")
            .arg("-H")
            .arg("accept: application/json")
            .arg("-H")
            .arg(format!("accept-language: {lang_code}"))
            .arg("--data-binary")
            .arg("@-");

        if let Some(tok) = bearer {
            let auth_val = if tok.to_ascii_lowercase().starts_with("bearer ") {
                tok.to_owned()
            } else {
                format!("Bearer {tok}")
            };
            cmd.arg("-H").arg(format!("authorization: {auth_val}"));
        }

        cmd.arg(&url)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd
            .spawn()
            .map_err(|e| SweetClientError::Network(format!("spawn curl: {e}")))?;

        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(&payload)
                .map_err(|e| SweetClientError::Network(format!("write request body: {e}")))?;
        }

        let output = child
            .wait_with_output()
            .map_err(|e| SweetClientError::Network(format!("curl wait: {e}")))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(SweetClientError::Network(format!(
                "curl failed: {}",
                stderr.trim()
            )));
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let (body_str, code_str) = stdout.rsplit_once('\n').ok_or_else(|| {
            SweetClientError::Format("missing HTTP status trailer from curl".to_owned())
        })?;
        let status_code: u16 = code_str.trim().parse().map_err(|_| {
            SweetClientError::Format(format!("invalid HTTP status '{}'", code_str.trim()))
        })?;

        if status_code == 401 || status_code == 403 {
            return Ok((status_code, Value::Null));
        }

        let parsed: Value = serde_json::from_str(body_str.trim()).map_err(|e| {
            SweetClientError::Format(format!("invalid JSON from {method} (HTTP {status_code}): {e}"))
        })?;
        Ok((status_code, parsed))
    }

    /// Fetches the live SWEET.TV channel list + EPG window and upserts it into `SweetStore`.
    pub fn sync_channels(
        &self,
        store: &SweetStore,
        now_s: i64,
        lang: LocaleCode,
    ) -> Result<usize, ServiceError> {
        let req = json!({
            "need_epg": true,
            "need_list": true,
            "need_categories": true,
            "need_icons": true,
            "need_big_icons": false,
            "need_offsets": false,
            "need_hash": false,
            "epg_current_time": now_s,
            "epg_limit_prev": 10,
            "epg_limit_next": 100
        });
        let raw_doc = self
            .post_json("TvService/GetChannels.json", &req, lang)
            .map_err(ServiceError::from)?;
        let clean_doc = sanitize_channels_doc(&raw_doc);
        let count = store.upsert_channels_with_locale(&clean_doc, now_s, lang)?;
        Ok(count)
    }
}

fn pick_keys(obj: &serde_json::Map<String, Value>, allowed: &[&str]) -> serde_json::Map<String, Value> {
    let mut out = serde_json::Map::new();
    for &k in allowed {
        if let Some(v) = obj.get(k) {
            out.insert(k.to_owned(), v.clone());
        }
    }
    out
}

/// Whitelist strictly catalog-only fields from upstream `TvService/GetChannels.json`
/// so upstream auth/stream/DRM metadata never enters `SweetStore`.
pub fn sanitize_channels_doc(raw: &Value) -> Value {
    let Some(root) = raw.as_object() else {
        return raw.clone();
    };
    let mut clean_root = serde_json::Map::new();
    if let Some(status) = root.get("status") {
        clean_root.insert("status".to_owned(), status.clone());
    }
    if let Some(cats) = root.get("categories").and_then(Value::as_array) {
        let clean_cats: Vec<Value> = cats
            .iter()
            .filter_map(Value::as_object)
            .map(|c| Value::Object(pick_keys(c, &["id", "caption", "name", "order"])))
            .collect();
        clean_root.insert("categories".to_owned(), Value::Array(clean_cats));
    }
    if let Some(list) = root.get("list").and_then(Value::as_array) {
        let clean_list: Vec<Value> = list
            .iter()
            .filter_map(Value::as_object)
            .map(|ch| {
                let mut c = pick_keys(
                    ch,
                    &[
                        "id",
                        "name",
                        "number",
                        "slug",
                        "icon_url",
                        "icon_v2_url",
                        "banner_url",
                        "category",
                        "catchup",
                        "catchup_duration",
                        "epg_days_past",
                        "epg_days_future",
                        "available",
                        "is_fast_channel",
                        "live_blackout",
                    ],
                );
                if let Some(epg) = ch.get("epg").and_then(Value::as_array) {
                    let clean_epg: Vec<Value> = epg
                        .iter()
                        .filter_map(Value::as_object)
                        .map(|p| {
                            Value::Object(pick_keys(
                                p,
                                &[
                                    "id",
                                    "text",
                                    "time_start",
                                    "time_stop",
                                    "available",
                                    "tv_show_id",
                                    "season_number",
                                    "episode_number",
                                    "description",
                                    "text_description",
                                    "image_url",
                                    "preview_url",
                                    "preview_url_ext",
                                ],
                            ))
                        })
                        .collect();
                    c.insert("epg".to_owned(), Value::Array(clean_epg));
                }
                Value::Object(c)
            })
            .collect();
        clean_root.insert("list".to_owned(), Value::Array(clean_list));
    }
    Value::Object(clean_root)
}

impl SweetHttpClient for LiveSweetHttpClient {
    fn post_json(
        &self,
        method: &str,
        body: &Value,
        lang: LocaleCode,
    ) -> Result<Value, SweetClientError> {
        let first_bearer = self.read_bearer();
        let (status, parsed) = self.execute_post(method, body, lang, first_bearer.as_deref())?;
        if status == 401 || status == 403 {
            let refreshed = self
                .try_refresh_bearer_coalesced(first_bearer.as_deref(), lang)
                .or_else(|| {
                    let reloaded = self.read_bearer();
                    if reloaded.is_some() && reloaded != first_bearer {
                        reloaded
                    } else {
                        None
                    }
                });
            if let Some(new_bearer) = refreshed {
                let (retry_status, retry_val) =
                    self.execute_post(method, body, lang, Some(new_bearer.as_str()))?;
                if retry_status == 401 || retry_status == 403 {
                    return Err(SweetClientError::Auth);
                }
                if retry_status >= 400 {
                    return Err(SweetClientError::Service(format!("HTTP {retry_status}")));
                }
                return Ok(retry_val);
            }
            return Err(SweetClientError::Auth);
        }
        if status >= 400 {
            return Err(SweetClientError::Service(format!("HTTP {status}")));
        }
        Ok(parsed)
    }
}

pub fn parse_setting_from_settings_xml(xml: &str, keys: &[&str]) -> Option<String> {
    for &key in keys {
        let needle = format!("id=\"{key}\"");
        if let Some(idx) = xml.find(&needle) {
            let after = &xml[idx + needle.len()..];
            if let Some(gt) = after.find('>') {
                let rest = &after[gt + 1..];
                if let Some(end) = rest.find("</setting>") {
                    let val = rest[..end].trim();
                    if !val.is_empty() {
                        return Some(val.to_owned());
                    }
                }
            }
        }
    }
    None
}

pub fn parse_bearer_from_settings_xml(xml: &str) -> Option<String> {
    parse_setting_from_settings_xml(xml, &["bearer", "access_token", "token"])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bearer_refresh_uuid_and_mac_from_settings_xml() {
        let xml = r#"<settings version="2">
            <setting id="bearer">Bearer old-tok</setting>
            <setting id="refresh_token">rt-12345</setting>
            <setting id="uuid">11111111-2222-3333-4444-555555555555</setting>
            <setting id="mac">aa:bb:cc:dd:ee:ff</setting>
        </settings>"#;
        assert_eq!(
            parse_bearer_from_settings_xml(xml).as_deref(),
            Some("Bearer old-tok")
        );
        assert_eq!(
            parse_setting_from_settings_xml(xml, &["refresh_token"]).as_deref(),
            Some("rt-12345")
        );
        assert_eq!(
            parse_setting_from_settings_xml(xml, &["uuid", "guid"]).as_deref(),
            Some("11111111-2222-3333-4444-555555555555")
        );
        assert_eq!(
            parse_setting_from_settings_xml(xml, &["mac"]).as_deref(),
            Some("aa:bb:cc:dd:ee:ff")
        );
    }

    #[test]
    fn concurrent_401_token_refresh_coalesces_to_single_call() {
        use std::sync::Barrier;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let client = Arc::new(LiveSweetHttpClient::new(None));
        {
            let mut guard = client.tokens.lock().unwrap();
            guard.bearer = Some("Bearer expired-tok".to_owned());
        }

        let refresh_calls = Arc::new(AtomicUsize::new(0));
        let barrier = Arc::new(Barrier::new(6));
        let mut handles = Vec::new();
        for _ in 0..6 {
            let c = Arc::clone(&client);
            let calls = Arc::clone(&refresh_calls);
            let b = Arc::clone(&barrier);
            handles.push(std::thread::spawn(move || {
                b.wait();
                c.try_refresh_bearer_with(Some("Bearer expired-tok"), || {
                    calls.fetch_add(1, Ordering::SeqCst);
                    std::thread::yield_now();
                    Some(("Bearer fresh-tok".to_owned(), Some("rt-rotated".to_owned())))
                })
            }));
        }

        for h in handles {
            let tok = h.join().expect("thread join");
            assert_eq!(tok.as_deref(), Some("Bearer fresh-tok"));
        }
        assert_eq!(
            refresh_calls.load(Ordering::SeqCst),
            1,
            "concurrent 401 refreshes must coalesce into a single token refresh call"
        );
    }
}
