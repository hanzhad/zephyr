use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use url::Url;

use crate::error::PluginError;
use crate::types::{StreamProtocolKind, StreamSpec};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct HandoffRequest {
    pub url: String,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub user_agent: Option<String>,
    #[serde(default)]
    pub referer: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NormalizedCastHandoff {
    pub stream: StreamSpec,
    /// Always `false`: core never launches Chromium or any external browser.
    pub browser_launched: bool,
}

const ALLOWED_PLAYBACK_HEADERS: &[(&str, &str)] = &[
    ("user-agent", "User-Agent"),
    ("referer", "Referer"),
    ("origin", "Origin"),
    ("accept", "Accept"),
    ("accept-language", "Accept-Language"),
    ("range", "Range"),
];

/// Validates and normalizes `.m3u8` / `.mp4` stream URLs submitted from the phone remote
/// (`http://`/`https://` allowlist, header sanitization, zero browser launch on core).
pub struct WebVideoCasterHandoff;

impl WebVideoCasterHandoff {
    pub fn validate_and_normalize(
        req: &HandoffRequest,
    ) -> Result<NormalizedCastHandoff, PluginError> {
        let (normalized_url, protocol) = validate_stream_url(&req.url)?;

        let mut merged_headers = req.headers.clone();
        if let Some(ua) = req.user_agent.as_deref()
            && !ua.trim().is_empty()
        {
            merged_headers
                .entry("User-Agent".to_owned())
                .or_insert_with(|| ua.to_owned());
        }
        if let Some(ref_url) = req.referer.as_deref()
            && !ref_url.trim().is_empty()
        {
            merged_headers
                .entry("Referer".to_owned())
                .or_insert_with(|| ref_url.to_owned());
        }

        let headers = sanitize_headers(&merged_headers)?;
        let title = req
            .title
            .as_deref()
            .map(sanitize_single_line)
            .filter(|s| !s.is_empty());

        Ok(NormalizedCastHandoff {
            stream: StreamSpec {
                url: normalized_url,
                protocol,
                headers,
                drm_license_url: None,
                title,
                quality_label: None,
                subtitles: Vec::new(),
            },
            browser_launched: false,
        })
    }
}

pub fn validate_stream_url(raw: &str) -> Result<(String, StreamProtocolKind), PluginError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(PluginError::InvalidUrl("URL must not be empty".to_owned()));
    }
    if trimmed.bytes().any(|b| b <= 0x20 || b == 0x7f) {
        return Err(PluginError::InvalidUrl(
            "URL must not contain whitespace or control characters".to_owned(),
        ));
    }

    let mut parsed = Url::parse(trimmed)
        .map_err(|e| PluginError::InvalidUrl(format!("malformed URL: {e}")))?;

    let scheme = parsed.scheme().to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return Err(PluginError::InvalidUrl(format!(
            "scheme `{scheme}` is not in http/https allowlist"
        )));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(PluginError::InvalidUrl(
            "embedded URL credentials are not allowed".to_owned(),
        ));
    }
    if parsed.host_str().is_none_or(str::is_empty) {
        return Err(PluginError::InvalidUrl("URL must contain a host".to_owned()));
    }

    let path_lower = parsed.path().to_ascii_lowercase();
    let protocol = if path_lower.ends_with(".m3u8") {
        StreamProtocolKind::Hls
    } else if path_lower.ends_with(".mp4") {
        StreamProtocolKind::Mp4
    } else {
        return Err(PluginError::InvalidUrl(
            "only .m3u8 (HLS) and .mp4 stream URLs are accepted".to_owned(),
        ));
    };

    parsed.set_fragment(None);
    Ok((parsed.to_string(), protocol))
}

pub fn sanitize_headers(
    raw_headers: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, PluginError> {
    let mut out = BTreeMap::new();
    for (raw_name, raw_val) in raw_headers {
        let lower = raw_name.trim().to_ascii_lowercase();
        let Some(&(_, canonical)) = ALLOWED_PLAYBACK_HEADERS
            .iter()
            .find(|&&(k, _)| k == lower)
        else {
            continue;
        };

        if raw_val.contains('\r') || raw_val.contains('\n') || raw_val.contains('\0') {
            return Err(PluginError::InvalidHeader(format!(
                "header `{canonical}` contains CR/LF/NUL control characters"
            )));
        }

        let cleaned = sanitize_single_line(raw_val);
        if cleaned.is_empty() {
            continue;
        }

        if matches!(canonical, "Referer" | "Origin") {
            let Ok(u) = Url::parse(&cleaned) else {
                continue;
            };
            if !matches!(u.scheme(), "http" | "https")
                || !u.username().is_empty()
                || u.password().is_some()
            {
                continue;
            }
            out.insert(canonical.to_owned(), u.to_string());
        } else {
            out.insert(canonical.to_owned(), cleaned);
        }
    }
    Ok(out)
}

fn sanitize_single_line(raw: &str) -> String {
    raw.chars()
        .filter(|&c| !c.is_control())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
