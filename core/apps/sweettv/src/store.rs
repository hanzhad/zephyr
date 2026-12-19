use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use regex::Regex;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Map, Value, json};
use tvos_protocol::{
    ChannelSummary, EpgProgram, LocaleCode, SecretRefused, contains_secret_pattern,
    guard_no_secrets,
};

use tvos_store::{StoreError, normalize_image_uri};

pub const DEFAULT_FUTURE_DAYS: i64 = 3;
pub const MAX_SWR_CACHE_ROWS: usize = 500;
pub const MAX_SWR_CACHE_BYTES: usize = 16 * 1024 * 1024;
const SCHEMA_VERSION: &str = "2";

const ALL_TABLES: &[&str] = &[
    "meta",
    "channel_categories",
    "channels",
    "programmes",
    "titles",
    "episodes",
    "collections",
    "search_index",
    "swr_cache",
];

const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS channel_categories (
    cat_id INTEGER PRIMARY KEY,
    caption TEXT NOT NULL DEFAULT '',
    sort_order INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS channels (
    cid TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    number INTEGER NOT NULL DEFAULT 0,
    slug TEXT NOT NULL DEFAULT '',
    icon_url TEXT NOT NULL DEFAULT '',
    icon_v2_url TEXT NOT NULL DEFAULT '',
    banner_url TEXT NOT NULL DEFAULT '',
    catchup INTEGER NOT NULL DEFAULT 0,
    catchup_duration INTEGER NOT NULL DEFAULT 0,
    epg_days_future INTEGER NOT NULL DEFAULT 3,
    available INTEGER NOT NULL DEFAULT 1,
    is_fast_channel INTEGER NOT NULL DEFAULT 0,
    quality INTEGER NOT NULL DEFAULT 0,
    category_json TEXT NOT NULL DEFAULT '[]',
    updated_at INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS programmes (
    cid TEXT NOT NULL,
    epg_id TEXT NOT NULL,
    title TEXT NOT NULL,
    base_title TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    show_id TEXT NOT NULL DEFAULT '',
    season_num INTEGER NOT NULL DEFAULT 0,
    episode_num INTEGER NOT NULL DEFAULT 0,
    time_start INTEGER NOT NULL,
    time_stop INTEGER NOT NULL,
    day_key TEXT NOT NULL,
    image_url TEXT NOT NULL DEFAULT '',
    preview_url TEXT NOT NULL DEFAULT '',
    can_archive INTEGER NOT NULL DEFAULT 0,
    available INTEGER NOT NULL DEFAULT 1,
    source TEXT NOT NULL DEFAULT 'epg',
    updated_at INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (cid, epg_id)
);
CREATE INDEX IF NOT EXISTS idx_prog_cid_window ON programmes(cid, time_start, time_stop);
CREATE INDEX IF NOT EXISTS idx_prog_window ON programmes(time_start, time_stop);
CREATE INDEX IF NOT EXISTS idx_prog_cid_day ON programmes(cid, day_key, time_start);
CREATE INDEX IF NOT EXISTS idx_prog_show ON programmes(show_id);

CREATE TABLE IF NOT EXISTS titles (
    title_key TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    title TEXT NOT NULL,
    subtitle TEXT NOT NULL DEFAULT '',
    description TEXT NOT NULL DEFAULT '',
    poster TEXT NOT NULL DEFAULT '',
    banner TEXT NOT NULL DEFAULT '',
    wide_art TEXT NOT NULL DEFAULT '',
    year INTEGER NOT NULL DEFAULT 0,
    duration INTEGER NOT NULL DEFAULT 0,
    imdb REAL NOT NULL DEFAULT 0.0,
    age_rating TEXT NOT NULL DEFAULT '',
    genres_json TEXT NOT NULL DEFAULT '[]',
    genre_names_json TEXT NOT NULL DEFAULT '[]',
    countries_json TEXT NOT NULL DEFAULT '[]',
    seasons_meta_json TEXT NOT NULL DEFAULT '[]',
    owner_id INTEGER NOT NULL DEFAULT 0,
    released INTEGER NOT NULL DEFAULT 1,
    vod_url TEXT NOT NULL DEFAULT '',
    seasons_count INTEGER NOT NULL DEFAULT 0,
    updated_at INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS episodes (
    title_key TEXT NOT NULL,
    ep_key TEXT NOT NULL,
    ep_id INTEGER NOT NULL DEFAULT 0,
    season_num INTEGER NOT NULL DEFAULT 0,
    episode_num INTEGER NOT NULL DEFAULT 0,
    title TEXT NOT NULL DEFAULT '',
    duration INTEGER NOT NULL DEFAULT 0,
    preview TEXT NOT NULL DEFAULT '',
    owner_id INTEGER NOT NULL DEFAULT 0,
    vod_url TEXT NOT NULL DEFAULT '',
    cid TEXT NOT NULL DEFAULT '',
    epg_id TEXT NOT NULL DEFAULT '',
    time_start INTEGER NOT NULL DEFAULT 0,
    time_stop INTEGER NOT NULL DEFAULT 0,
    coming_soon INTEGER NOT NULL DEFAULT 0,
    release_date TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (title_key, ep_key)
);
CREATE INDEX IF NOT EXISTS idx_ep_title ON episodes(title_key, season_num, episode_num);

CREATE TABLE IF NOT EXISTS collections (
    col_id TEXT PRIMARY KEY,
    title TEXT NOT NULL DEFAULT '',
    kind TEXT NOT NULL DEFAULT '',
    items_json TEXT NOT NULL DEFAULT '[]',
    updated_at INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS search_index (
    norm_key TEXT NOT NULL,
    entity_type TEXT NOT NULL,
    entity_id TEXT NOT NULL,
    display_title TEXT NOT NULL,
    rank_boost INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (entity_type, entity_id)
);
CREATE INDEX IF NOT EXISTS idx_search_norm ON search_index(norm_key);

CREATE TABLE IF NOT EXISTS swr_cache (
    key TEXT PRIMARY KEY,
    payload BLOB NOT NULL,
    size_bytes INTEGER NOT NULL,
    fetched_at REAL NOT NULL,
    ttl_s REAL NOT NULL,
    last_used_at REAL NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_swr_last_used ON swr_cache(last_used_at);
"#;

#[derive(Debug, Clone, PartialEq)]
pub struct SwrHit {
    pub data: Value,
    pub stale: bool,
    pub fetched_at: f64,
    pub age_s: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NormalizedChannel {
    pub cid: String,
    pub name: String,
    pub number: i64,
    pub slug: String,
    pub icon_url: String,
    pub icon_v2_url: String,
    pub banner_url: String,
    pub catchup: bool,
    pub catchup_duration: i64,
    pub epg_days_future: i64,
    pub available: bool,
    pub is_fast_channel: bool,
    pub quality: i64,
    pub category: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NormalizedProgramme {
    pub epg_id: String,
    pub cid: String,
    pub title: String,
    pub base_title: String,
    pub description: String,
    pub show_id: String,
    pub season_num: i64,
    pub episode_num: i64,
    pub time_start: i64,
    pub time_stop: i64,
    pub day_key: String,
    pub image_url: String,
    pub preview_url: String,
    pub can_archive: bool,
    pub available: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NormalizedCategory {
    pub id: i64,
    pub caption: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NormalizedChannelsDoc {
    pub status: String,
    pub categories: Vec<NormalizedCategory>,
    pub channels: Vec<NormalizedChannel>,
    pub programmes: Vec<NormalizedProgramme>,
}

// ---- Pure Core Normalizers & Guards ----------------------------------------------------------

/// Refuse credentials (`SecretRefused`) as well as `watch_info` / `GetLink` stream & license URLs.
pub fn guard_no_sweet_secrets(val: &Value, field: &str) -> Result<(), SecretRefused> {
    guard_no_secrets(val, field)?;
    if contains_forbidden_sweet_data(val, 0) {
        return Err(SecretRefused {
            field: field.to_owned(),
        });
    }
    Ok(())
}

fn contains_forbidden_sweet_data(val: &Value, depth: usize) -> bool {
    if depth > 32 {
        return true;
    }
    match val {
        Value::String(s) => is_forbidden_stream_url(s),
        Value::Array(arr) => arr
            .iter()
            .any(|item| contains_forbidden_sweet_data(item, depth + 1)),
        Value::Object(map) => {
            let has_link_type = map
                .get("link_type")
                .and_then(Value::as_str)
                .is_some_and(|t| {
                    matches!(
                        t.to_ascii_uppercase().as_str(),
                        "HLS" | "DASH" | "SMOOTH" | "MP4"
                    )
                });
            let has_url = map.get("url").and_then(Value::as_str).is_some_and(|u| !u.is_empty());
            if has_link_type && has_url {
                return true;
            }
            for (k, v) in map {
                let norm_k = k.to_ascii_lowercase().replace(['-', ' '], "_");
                if matches!(
                    norm_k.as_str(),
                    "watch_info" | "http_stream" | "license_url" | "stream_url" | "get_link" | "getlink"
                ) {
                    return true;
                }
                if contains_forbidden_sweet_data(v, depth + 1) {
                    return true;
                }
            }
            false
        }
        _ => false,
    }
}

fn is_forbidden_stream_url(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    lower.contains("/getlink")
        || lower.contains("getlink.json")
        || lower.contains("watch_info")
}

#[derive(Clone, Copy)]
struct PrefixRule {
    prefix: &'static str,
    require_punctuation: bool,
}

const fn rule(prefix: &'static str, require_punctuation: bool) -> PrefixRule {
    PrefixRule {
        prefix,
        require_punctuation,
    }
}

const UK_PROGRAMME_PREFIXES: &[PrefixRule] = &[
    rule("Прем'єра", false),
    rule("Прем’єра", false),
    rule("Новинка", true),
    rule("Анонс", false),
    rule("Х/ф", false),
    rule("Т/с", false),
    rule("Д/ф", false),
    rule("М/ф", false),
    rule("Д/с", false),
    rule("М/с", false),
    rule("Х/с", false),
];

const RU_PROGRAMME_PREFIXES: &[PrefixRule] = &[
    rule("Премьера", false),
    rule("Новинка", true),
    rule("Анонс", false),
    rule("Х/ф", false),
    rule("Т/с", false),
    rule("Д/ф", false),
    rule("М/ф", false),
    rule("Д/с", false),
    rule("М/с", false),
    rule("Х/с", false),
];

const EN_PROGRAMME_PREFIXES: &[PrefixRule] = &[
    rule("Feature Film", true),
    rule("TV Series", true),
    rule("Documentary", true),
    rule("Animation", true),
    rule("Premiere", true),
    rule("Preview", true),
    rule("New", true),
];

/// Cross-locale unambiguous markers used only as secondary fallback when content language
/// differs from the active UI `LocaleCode` (excluding ambiguous short English words like `New`).
const CROSS_LOCALE_FALLBACK_PREFIXES: &[PrefixRule] = &[
    rule("Прем'єра", false),
    rule("Прем’єра", false),
    rule("Премьера", false),
    rule("Новинка", true),
    rule("Анонс", false),
    rule("Х/ф", false),
    rule("Т/с", false),
    rule("Д/ф", false),
    rule("М/ф", false),
    rule("Д/с", false),
    rule("М/с", false),
    rule("Х/с", false),
    rule("Feature Film", true),
    rule("TV Series", true),
    rule("Documentary", true),
    rule("Animation", true),
    rule("Premiere", true),
];

fn prefixes_for_locale(locale: LocaleCode) -> &'static [PrefixRule] {
    match locale {
        LocaleCode::Uk => UK_PROGRAMME_PREFIXES,
        LocaleCode::Ru => RU_PROGRAMME_PREFIXES,
        LocaleCode::En => EN_PROGRAMME_PREFIXES,
    }
}

fn is_punctuation_separator(c: char) -> bool {
    matches!(c, ':' | '.' | '!' | '·' | '—' | '-')
}

fn is_prefix_separator(c: char) -> bool {
    c.is_whitespace() || is_punctuation_separator(c)
}

fn strip_prefix_case_insensitive(s: &str, rule: PrefixRule) -> Option<&str> {
    let mut s_chars = s.char_indices();
    for p_ch in rule.prefix.chars() {
        let (_, s_ch) = s_chars.next()?;
        if !s_ch.to_lowercase().eq(p_ch.to_lowercase()) {
            return None;
        }
    }
    let after_idx = match s_chars.next() {
        Some((idx, next_ch)) => {
            if !is_prefix_separator(next_ch) {
                return None;
            }
            idx
        }
        None => return None,
    };
    let tail = &s[after_idx..];
    if rule.require_punctuation {
        let after_ws = tail.trim_start_matches(char::is_whitespace);
        let first = after_ws.chars().next()?;
        if !is_punctuation_separator(first) {
            return None;
        }
    }
    let rest = tail.trim_start_matches(is_prefix_separator);
    Some(rest)
}

fn strip_leading_prefixes(input: &str, locale: LocaleCode) -> String {
    let primary = prefixes_for_locale(locale);
    let mut current = input.trim_start();
    loop {
        let mut matched = false;
        for &rule in primary {
            if let Some(rest) = strip_prefix_case_insensitive(current, rule) {
                current = rest;
                matched = true;
                break;
            }
        }
        if !matched {
            for &rule in CROSS_LOCALE_FALLBACK_PREFIXES {
                if let Some(rest) = strip_prefix_case_insensitive(current, rule) {
                    current = rest;
                    matched = true;
                    break;
                }
            }
        }
        if !matched {
            break;
        }
    }
    current.to_owned()
}

/// Strip leading promotional/format prefixes for `locale` and outer quotes.
pub fn strip_programme_prefix(title: &str, locale: LocaleCode) -> String {
    let raw_norm = collapse_ws(title);
    if raw_norm.is_empty() {
        return String::new();
    }

    let step1 = strip_leading_prefixes(&raw_norm, locale);
    let step2 = strip_outer_quotes(step1.trim());
    let step3 = strip_leading_prefixes(&step2, locale);
    let step4 = strip_outer_quotes(step3.trim());
    let out = collapse_ws(&step4);
    if out.is_empty() { raw_norm } else { out }
}

/// Strip leading promotional prefixes and trailing season/episode suffixes for show grouping.
pub fn base_show_title(title: &str, locale: LocaleCode) -> String {
    static MARKER_RE: OnceLock<Regex> = OnceLock::new();
    let marker_re = MARKER_RE.get_or_init(|| {
        Regex::new(
            r"(?i)(?:\s*[—\-.,:]+\s*|\s+)(?:Season|Episode|Сезон|Серія|Серия|Епізод|Эпизод|Випуск|Выпуск|Частина|Часть)\s+[0-9]+\b.*$",
        )
        .expect("valid show marker regex")
    });

    let cleaned = strip_programme_prefix(title, locale);
    if cleaned.is_empty() {
        return String::new();
    }
    let stripped = marker_re.replace(&cleaned, "").trim().to_owned();
    if !stripped.is_empty() && stripped != cleaned {
        return strip_programme_prefix(&stripped, locale);
    }
    for sep in [" — ", " - "] {
        if let Some((head, tail)) = cleaned.split_once(sep)
            && !head.is_empty()
            && tail.chars().take(12).any(|c| c.is_ascii_digit())
        {
            return strip_programme_prefix(head, locale);
        }
    }
    if let Some((head, tail)) = cleaned.split_once(". ")
        && !head.is_empty()
        && tail.chars().any(|c| c.is_ascii_digit())
    {
        return strip_programme_prefix(head, locale);
    }
    cleaned
}

/// Return `true` if a programme is within the channel's catch-up archive window.
pub fn compute_can_archive(
    catchup: bool,
    catchup_duration_days: i64,
    available: bool,
    time_start_s: i64,
    now_s: i64,
) -> bool {
    if !catchup || !available {
        return false;
    }
    if catchup_duration_days <= 0 || time_start_s <= 0 || time_start_s > now_s {
        return false;
    }
    (now_s - time_start_s) <= catchup_duration_days * 86_400
}

/// Normalize a 64-bit numeric ID from integer or decimal string (> 0 -> decimal string, else `""`).
pub fn normalize_id(val: &Value) -> String {
    match safe_int(val) {
        Some(n) if n > 0 => n.to_string(),
        _ => String::new(),
    }
}

/// Normalize a timestamp from seconds or milliseconds (int/float/decimal string) into Unix seconds.
pub fn normalize_timestamp(val: &Value) -> i64 {
    match safe_int(val) {
        Some(n) if n > 100_000_000_000 => n / 1000,
        Some(n) => n,
        None => 0,
    }
}

fn safe_int(val: &Value) -> Option<i64> {
    match val {
        Value::Number(num) => {
            if let Some(i) = num.as_i64() {
                (i.abs() < 1_000_000_000_000_000).then_some(i)
            } else if let Some(u) = num.as_u64() {
                i64::try_from(u)
                    .ok()
                    .filter(|i| *i < 1_000_000_000_000_000)
            } else if let Some(f) = num.as_f64() {
                (f.is_finite() && f.abs() < 1e15).then_some(f as i64)
            } else {
                None
            }
        }
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() || trimmed.len() > 16 {
                return None;
            }
            trimmed
                .parse::<i64>()
                .ok()
                .filter(|i| i.abs() < 1_000_000_000_000_000)
        }
        _ => None,
    }
}

fn safe_float(val: &Value, default: f64) -> f64 {
    match val {
        Value::Number(num) => num
            .as_f64()
            .filter(|f| f.is_finite())
            .unwrap_or(default),
        Value::String(s) => s
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|f| f.is_finite())
            .unwrap_or(default),
        _ => default,
    }
}

fn safe_str(val: Option<&Value>, limit: usize) -> String {
    let Some(Value::String(s)) = val else {
        return String::new();
    };
    let cleaned: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    collapse_ws(&cleaned).chars().take(limit).collect()
}

fn https_url(val: Option<&Value>, limit: usize) -> String {
    let Some(Value::String(raw)) = val else {
        return String::new();
    };
    let u = normalize_image_uri(raw);
    let out = if let Some(rest) = u.strip_prefix("//") {
        format!("https://{rest}")
    } else if let Some(rest) = u.strip_prefix("http://") {
        format!("https://{rest}")
    } else if u.starts_with("https://") {
        u
    } else {
        String::new()
    };
    out.chars().take(limit).collect()
}

fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn strip_outer_quotes(text: &str) -> String {
    const PAIRS: &[(char, char)] = &[
        ('"', '"'),
        ('«', '»'),
        ('„', '“'),
        ('“', '”'),
    ];
    let mut s = text.trim().to_owned();
    loop {
        let mut matched = false;
        for &(l, r) in PAIRS {
            if s.starts_with(l) && s.ends_with(r) && s.len() >= l.len_utf8() + r.len_utf8() {
                let inner = s[l.len_utf8()..s.len() - r.len_utf8()].trim();
                if !inner.is_empty() {
                    s = inner.to_owned();
                    matched = true;
                    break;
                }
            }
        }
        if !matched {
            break;
        }
    }
    s
}

/// Convert Unix seconds to UTC `YYYY-MM-DD`.
pub fn day_key_from_ts(ts: i64) -> String {
    let days = ts.div_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Parse UTC `YYYY-MM-DD` into `[start_s, end_s)` bounds.
pub fn day_bounds(day_key: &str) -> Option<(i64, i64)> {
    let parts: Vec<&str> = day_key.split('-').collect();
    if parts.len() != 3 {
        return None;
    }
    let y: i64 = parts[0].parse().ok()?;
    let m: u32 = parts[1].parse().ok()?;
    let d: u32 = parts[2].parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let days = days_from_civil(y, m, d);
    let lo = days * 86_400;
    Some((lo, lo + 86_400))
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    (y + i64::from(m <= 2), m, d)
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = y - i64::from(m <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m_adj = if m > 2 { m - 3 } else { m + 9 } as u64;
    let doy = (153 * m_adj + 2) / 5 + u64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + (doe as i64) - 719_468
}

fn parse_int_list(val: Option<&Value>) -> Vec<i64> {
    let Some(Value::Array(items)) = val else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in items {
        if let Some(v) = safe_int(item)
            && !out.contains(&v)
        {
            out.push(v);
        }
    }
    out
}

fn normalize_epg_record(
    p: &Value,
    cid: &str,
    catchup: bool,
    catchup_duration: i64,
    ch_available: bool,
    now_ts: i64,
    locale: LocaleCode,
) -> Option<NormalizedProgramme> {
    let obj = p.as_object()?;
    let eid = obj
        .get("id")
        .or_else(|| obj.get("epg"))
        .map(normalize_id)
        .unwrap_or_default();
    let t_start = obj
        .get("time_start")
        .or_else(|| obj.get("start"))
        .map(normalize_timestamp)
        .unwrap_or(0);
    let mut t_stop = obj
        .get("time_stop")
        .or_else(|| obj.get("stop"))
        .map(normalize_timestamp)
        .unwrap_or(0);
    let title = safe_str(obj.get("text").or_else(|| obj.get("title")), 200);
    if eid.is_empty() || t_start <= 0 || title.is_empty() {
        return None;
    }
    if t_stop <= t_start {
        t_stop = t_start;
    }
    let prog_avail = obj.get("available").and_then(Value::as_bool) != Some(false);
    let explicit_arch = obj
        .get("can_archive")
        .or_else(|| obj.get("playable_in_archive"))
        .and_then(Value::as_bool);
    let can_archive = match explicit_arch {
        Some(flag) => flag && prog_avail,
        None => compute_can_archive(
            catchup && ch_available,
            catchup_duration,
            prog_avail,
            t_start,
            now_ts,
        ),
    };
    let show_id = obj
        .get("tv_show_id")
        .or_else(|| obj.get("show_id"))
        .and_then(safe_int)
        .filter(|id| *id > 0)
        .map(|id| id.to_string())
        .unwrap_or_default();
    let season_num = obj
        .get("season_number")
        .or_else(|| obj.get("season"))
        .and_then(safe_int)
        .unwrap_or(0)
        .max(0);
    let episode_num = obj
        .get("episode_number")
        .or_else(|| obj.get("episode"))
        .and_then(safe_int)
        .unwrap_or(0)
        .max(0);
    let image_url = https_url(obj.get("image_url"), 400);
    let preview_url = [
        obj.get("preview_url_ext"),
        obj.get("preview_url"),
        obj.get("preview"),
    ]
    .into_iter()
    .map(|v| https_url(v, 400))
    .find(|s| !s.is_empty())
    .unwrap_or_default();

    Some(NormalizedProgramme {
        epg_id: eid,
        cid: cid.to_owned(),
        base_title: base_show_title(&title, locale),
        title,
        description: safe_str(obj.get("description"), 1000),
        show_id,
        season_num,
        episode_num,
        time_start: t_start,
        time_stop: t_stop,
        day_key: day_key_from_ts(t_start),
        image_url,
        preview_url,
        can_archive,
        available: prog_avail,
    })
}

pub fn normalize_channels_payload(doc: &Value, now_s: i64) -> NormalizedChannelsDoc {
    normalize_channels_payload_with_locale(doc, now_s, LocaleCode::Ru)
}

pub fn normalize_channels_payload_with_locale(
    doc: &Value,
    now_s: i64,
    locale: LocaleCode,
) -> NormalizedChannelsDoc {
    let Some(obj) = doc.as_object() else {
        return NormalizedChannelsDoc {
            status: String::new(),
            categories: Vec::new(),
            channels: Vec::new(),
            programmes: Vec::new(),
        };
    };

    let status = match obj.get("status").and_then(Value::as_str) {
        Some(s) if !s.trim().is_empty() => safe_str(obj.get("status"), 64),
        _ if obj.get("list").is_some_and(Value::is_array) => "OK".to_owned(),
        _ => String::new(),
    };

    let mut cat_candidates: Vec<(i64, usize, NormalizedCategory)> = Vec::new();
    let mut seen_cats = HashSet::new();
    if let Some(Value::Array(raw_cats)) = obj.get("categories") {
        for (idx, cat) in raw_cats.iter().enumerate() {
            let Some(c_obj) = cat.as_object() else {
                continue;
            };
            let Some(cat_id) = c_obj.get("id").and_then(safe_int) else {
                continue;
            };
            if !seen_cats.insert(cat_id) {
                continue;
            }
            let caption = safe_str(
                c_obj.get("caption").or_else(|| c_obj.get("name")),
                120,
            );
            let sort_ord = c_obj
                .get("order")
                .and_then(safe_int)
                .unwrap_or(1_000_000 + idx as i64);
            cat_candidates.push((
                sort_ord,
                idx,
                NormalizedCategory {
                    id: cat_id,
                    caption,
                },
            ));
        }
    }
    cat_candidates.sort_by_key(|item| (item.0, item.1));
    let categories = cat_candidates.into_iter().map(|item| item.2).collect();

    let mut channels = Vec::new();
    let mut programmes = Vec::new();
    let mut seen_cids = HashSet::new();
    if let Some(Value::Array(raw_list)) = obj.get("list") {
        for ch in raw_list {
            let Some(ch_obj) = ch.as_object() else {
                continue;
            };
            let cid = ch_obj.get("id").map(normalize_id).unwrap_or_default();
            if cid.is_empty() || !seen_cids.insert(cid.clone()) {
                continue;
            }
            let name_raw = safe_str(ch_obj.get("name"), 120);
            let name = if name_raw.is_empty() {
                cid.clone()
            } else {
                name_raw
            };
            let avail = ch_obj.get("available").and_then(Value::as_bool) != Some(false);
            let catchup = ch_obj
                .get("catchup")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let cdur = ch_obj
                .get("catchup_duration")
                .and_then(safe_int)
                .unwrap_or(0)
                .max(0);
            let future_days = ch_obj
                .get("epg_days_future")
                .and_then(safe_int)
                .unwrap_or(DEFAULT_FUTURE_DAYS)
                .max(0);
            let icon_v2 = {
                let u = https_url(ch_obj.get("icon_v2_url"), 400);
                if u.is_empty() {
                    safe_str(ch_obj.get("icon_v2_url"), 400)
                } else {
                    u
                }
            };
            let icon_plain = {
                let u = https_url(ch_obj.get("icon_url"), 400);
                if u.is_empty() {
                    safe_str(ch_obj.get("icon_url"), 400)
                } else {
                    u
                }
            };
            let icon_url = if icon_v2.is_empty() {
                icon_plain
            } else {
                icon_v2.clone()
            };
            let banner_url = {
                let u = https_url(ch_obj.get("banner_url"), 400);
                if u.is_empty() {
                    safe_str(ch_obj.get("banner_url"), 400)
                } else {
                    u
                }
            };
            let category = parse_int_list(ch_obj.get("category"));

            channels.push(NormalizedChannel {
                cid: cid.clone(),
                name,
                number: ch_obj.get("number").and_then(safe_int).unwrap_or(0),
                slug: safe_str(ch_obj.get("slug"), 120),
                icon_url: icon_url.clone(),
                icon_v2_url: if icon_v2.is_empty() { icon_url } else { icon_v2 },
                banner_url,
                catchup,
                catchup_duration: cdur,
                epg_days_future: future_days,
                available: avail,
                is_fast_channel: ch_obj
                    .get("is_fast_channel")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                quality: ch_obj.get("quality").and_then(safe_int).unwrap_or(0),
                category,
            });

            if let Some(Value::Array(raw_epg)) = ch_obj.get("epg") {
                let mut seen_epg = HashSet::new();
                for p in raw_epg {
                    if let Some(pr) =
                        normalize_epg_record(p, &cid, catchup, cdur, avail, now_s, locale)
                        && seen_epg.insert(pr.epg_id.clone())
                    {
                        programmes.push(pr);
                    }
                }
            }
        }
    }

    NormalizedChannelsDoc {
        status,
        categories,
        channels,
        programmes,
    }
}

// ---- Thin WAL SQLite Shell -------------------------------------------------------------------

/// Thread-safe SQLite WAL Anti-Corruption Layer for SWEET.TV catalog data.
pub struct SweetStore {
    conn: Mutex<Connection>,
}

impl SweetStore {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        let p = path.as_ref();
        if let Some(parent) = p.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(p)?;
        Self::init_connection(conn)
    }

    pub fn open_in_memory() -> Result<Self, StoreError> {
        let conn = Connection::open_in_memory()?;
        Self::init_connection(conn)
    }

    fn init_connection(conn: Connection) -> Result<Self, StoreError> {
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             PRAGMA temp_store=MEMORY;
             PRAGMA busy_timeout=3000;",
        )?;
        Self::ensure_schema(&conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn ensure_schema(conn: &Connection) -> Result<(), StoreError> {
        let mut existing = HashSet::new();
        {
            let mut stmt =
                conn.prepare("SELECT name FROM sqlite_master WHERE type='table'")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            for name in rows {
                existing.insert(name?);
            }
        }

        let mut needs_reset = false;
        if existing.contains("programmes") && !existing.contains("meta") {
            needs_reset = true;
        } else if existing.contains("meta") {
            let ver: Option<String> = conn
                .query_row(
                    "SELECT value FROM meta WHERE key = 'schema_version'",
                    [],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(v) = ver
                && v != SCHEMA_VERSION
            {
                needs_reset = true;
            }
        }

        if needs_reset {
            for tbl in ALL_TABLES {
                conn.execute(&format!("DROP TABLE IF EXISTS {tbl}"), [])?;
            }
        }

        conn.execute_batch(SCHEMA_SQL)?;
        conn.execute(
            "INSERT INTO meta(key, value) VALUES ('schema_version', ?1)
             ON CONFLICT(key) DO NOTHING",
            params![SCHEMA_VERSION],
        )?;
        Ok(())
    }

    pub fn journal_mode(&self) -> Result<String, StoreError> {
        let conn = self.conn.lock().expect("SweetStore mutex poisoned");
        let mode: String = conn.query_row("PRAGMA journal_mode", [], |r| r.get(0))?;
        Ok(mode)
    }

    pub fn record_sync_error(&self, code: &str, now_s: i64) -> Result<(), StoreError> {
        if contains_secret_pattern(code) {
            return Err(StoreError::SecretRefused(SecretRefused {
                field: "sync_error".to_owned(),
            }));
        }
        let err_code = if code.trim().is_empty() {
            "ERROR".to_owned()
        } else {
            safe_str(Some(&Value::String(code.to_owned())), 64)
        };
        let mut conn = self.conn.lock().expect("SweetStore mutex poisoned");
        let tx = conn.transaction()?;
        set_meta(&tx, "last_sync_error", &err_code)?;
        set_meta(&tx, "last_sync_error_at", &now_s.to_string())?;
        tx.commit()?;
        Ok(())
    }

    /// Atomically reconcile channels, categories, inline EPG, and `search_index`.
    pub fn upsert_channels(&self, channels_doc: &Value, now_s: i64) -> Result<usize, StoreError> {
        self.upsert_channels_with_locale(channels_doc, now_s, LocaleCode::Ru)
    }

    /// Atomically reconcile channels, categories, inline EPG, and `search_index` using `locale`
    /// for EPG prefix normalization.
    pub fn upsert_channels_with_locale(
        &self,
        channels_doc: &Value,
        now_s: i64,
        locale: LocaleCode,
    ) -> Result<usize, StoreError> {
        guard_no_sweet_secrets(channels_doc, "channels_doc")?;
        let Some(obj) = channels_doc.as_object() else {
            return Ok(0);
        };
        let norm = normalize_channels_payload_with_locale(channels_doc, now_s, locale);
        if obj.contains_key("status") && norm.status != "OK" {
            let err = if norm.status.is_empty() {
                "ERROR"
            } else {
                &norm.status
            };
            self.record_sync_error(err, now_s)?;
            return Ok(0);
        }
        if norm.status != "OK" {
            return Ok(0);
        }

        let mut conn = self.conn.lock().expect("SweetStore mutex poisoned");
        let tx = conn.transaction()?;

        if norm.channels.is_empty() {
            tx.execute("DELETE FROM channels", [])?;
            tx.execute("DELETE FROM programmes", [])?;
            tx.execute("DELETE FROM search_index WHERE entity_type = 'channel'", [])?;
        } else {
            let new_cids: HashSet<&str> =
                norm.channels.iter().map(|c| c.cid.as_str()).collect();
            let existing_cids: Vec<String> = {
                let mut stmt = tx.prepare("SELECT cid FROM channels")?;
                stmt.query_map([], |r| r.get::<_, String>(0))?
                    .collect::<Result<Vec<_>, _>>()?
            };
            for old_cid in existing_cids {
                if !new_cids.contains(old_cid.as_str()) {
                    tx.execute("DELETE FROM channels WHERE cid = ?1", params![old_cid])?;
                    tx.execute("DELETE FROM programmes WHERE cid = ?1", params![old_cid])?;
                    tx.execute(
                        "DELETE FROM search_index WHERE entity_type = 'channel' AND entity_id = ?1",
                        params![old_cid],
                    )?;
                }
            }
        }

        if obj.get("categories").is_some_and(Value::is_array) {
            tx.execute("DELETE FROM channel_categories", [])?;
            let mut cat_stmt = tx.prepare(
                "INSERT INTO channel_categories(cat_id, caption, sort_order) VALUES (?1, ?2, ?3)",
            )?;
            for (idx, cat) in norm.categories.iter().enumerate() {
                cat_stmt.execute(params![cat.id, cat.caption, idx as i64])?;
            }
        }

        {
            let mut ch_stmt = tx.prepare(
                "INSERT INTO channels(
                   cid, name, number, slug, icon_url, icon_v2_url, banner_url,
                   catchup, catchup_duration, epg_days_future, available,
                   is_fast_channel, quality, category_json, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
                 ON CONFLICT(cid) DO UPDATE SET
                   name=excluded.name, number=excluded.number, slug=excluded.slug,
                   icon_url=excluded.icon_url, icon_v2_url=excluded.icon_v2_url,
                   banner_url=excluded.banner_url, catchup=excluded.catchup,
                   catchup_duration=excluded.catchup_duration,
                   epg_days_future=excluded.epg_days_future,
                   available=excluded.available, is_fast_channel=excluded.is_fast_channel,
                   quality=excluded.quality, category_json=excluded.category_json,
                   updated_at=excluded.updated_at",
            )?;
            let mut search_stmt = tx.prepare(
                "INSERT INTO search_index(norm_key, entity_type, entity_id, display_title, rank_boost)
                 VALUES (?1, 'channel', ?2, ?3, ?4)
                 ON CONFLICT(entity_type, entity_id) DO UPDATE SET
                   norm_key=excluded.norm_key,
                   display_title=excluded.display_title,
                   rank_boost=excluded.rank_boost",
            )?;

            for ch in &norm.channels {
                let cat_json = serde_json::to_string(&ch.category)?;
                ch_stmt.execute(params![
                    ch.cid,
                    ch.name,
                    ch.number,
                    ch.slug,
                    ch.icon_url,
                    ch.icon_v2_url,
                    ch.banner_url,
                    i64::from(ch.catchup),
                    ch.catchup_duration,
                    ch.epg_days_future,
                    i64::from(ch.available),
                    i64::from(ch.is_fast_channel),
                    ch.quality,
                    cat_json,
                    now_s,
                ])?;
                let rank_boost = if ch.available { 100 } else { 10 };
                search_stmt.execute(params![
                    ch.name.to_lowercase(),
                    ch.cid,
                    ch.name,
                    rank_boost
                ])?;
            }
        }

        if !norm.programmes.is_empty() {
            upsert_prog_rows(&tx, &norm.programmes, "channels", now_s)?;
        }

        set_meta(&tx, "channels_updated_at", &now_s.to_string())?;
        set_meta(&tx, "last_sync_error", "")?;
        tx.commit()?;
        Ok(norm.channels.len())
    }

    pub fn get_channel_summaries(&self) -> Result<Vec<ChannelSummary>, StoreError> {
        let conn = self.conn.lock().expect("SweetStore mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT cid, number, name, icon_v2_url, icon_url, catchup, catchup_duration, category_json
             FROM channels
             ORDER BY CASE WHEN number > 0 THEN 0 ELSE 1 END, number ASC, CAST(cid AS INTEGER) ASC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                let cid: String = r.get(0)?;
                let number: i64 = r.get(1)?;
                let name: String = r.get(2)?;
                let icon_v2: String = r.get(3)?;
                let icon_url: String = r.get(4)?;
                let catchup: i64 = r.get(5)?;
                let cdur: i64 = r.get(6)?;
                let cat_json: String = r.get(7)?;
                Ok((cid, number, name, icon_v2, icon_url, catchup, cdur, cat_json))
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let mut out = Vec::with_capacity(rows.len());
        for (cid, number, name, icon_v2, icon_url, catchup, cdur, cat_json) in rows {
            let cats: Vec<i64> = serde_json::from_str(&cat_json).unwrap_or_default();
            let logo = if !icon_v2.is_empty() {
                icon_v2
            } else if !icon_url.is_empty() {
                icon_url
            } else {
                format!("cache://logo/{cid}.webp")
            };
            let archive_hours = if catchup != 0 && cdur > 0 {
                (cdur as u32).saturating_mul(24)
            } else {
                0
            };
            let mut cat_strings: Vec<String> = cats.into_iter().map(|c| c.to_string()).collect();
            if number > 0 && number <= 60 && !cat_strings.iter().any(|c| c == "main") {
                cat_strings.push("main".to_owned());
            }
            out.push(ChannelSummary {
                id: cid,
                number: number.max(0) as u32,
                title: name,
                logo_uri: logo,
                archive_hours,
                categories: (!cat_strings.is_empty()).then_some(cat_strings),
                favourite: None,
            });
        }
        Ok(out)
    }

    pub fn upsert_epg(
        &self,
        cid: &str,
        records: &[Value],
        now_s: i64,
        source: &str,
    ) -> Result<usize, StoreError> {
        self.upsert_epg_with_locale(cid, records, now_s, source, LocaleCode::Ru)
    }

    pub fn upsert_epg_with_locale(
        &self,
        cid: &str,
        records: &[Value],
        now_s: i64,
        source: &str,
        locale: LocaleCode,
    ) -> Result<usize, StoreError> {
        let recs_val = Value::Array(records.to_vec());
        guard_no_sweet_secrets(&recs_val, "epg_records")?;
        let cid_s = normalize_id(&Value::String(cid.to_owned()));
        if cid_s.is_empty() || records.is_empty() {
            return Ok(0);
        }

        let mut conn = self.conn.lock().expect("SweetStore mutex poisoned");
        let ch_row: Option<(i64, i64, i64)> = conn
            .query_row(
                "SELECT catchup, catchup_duration, available FROM channels WHERE cid = ?1",
                params![cid_s],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let (catchup, cdur, ch_avail) = match ch_row {
            Some((c, d, a)) => (c != 0, d.max(0), a != 0),
            None => (false, 0, true),
        };

        let mut seen = HashSet::new();
        let mut progs = Vec::new();
        for p in records {
            if let Some(pr) =
                normalize_epg_record(p, &cid_s, catchup, cdur, ch_avail, now_s, locale)
                && seen.insert(pr.epg_id.clone())
            {
                progs.push(pr);
            }
        }
        if progs.is_empty() {
            return Ok(0);
        }
        let tx = conn.transaction()?;
        upsert_prog_rows(&tx, &progs, source, now_s)?;
        tx.commit()?;
        Ok(progs.len())
    }

    /// Loads all stored EPG programmes intersecting `[from_ms, to_ms]` across all synced channels
    /// in a single indexed scan, converting Unix seconds to milliseconds and stripping prefixes
    /// using `locale`.
    pub fn load_epg_window(
        &self,
        from_ms: i64,
        to_ms: i64,
        locale: LocaleCode,
    ) -> Result<Vec<EpgProgram>, StoreError> {
        if to_ms < from_ms {
            return Ok(Vec::new());
        }
        let from_s = from_ms.div_euclid(1000);
        let to_s = to_ms.saturating_add(999).div_euclid(1000);
        let conn = self.conn.lock().expect("SweetStore mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT epg_id, cid, title, description, time_start, time_stop,
                    image_url, preview_url, can_archive, available
             FROM programmes
             WHERE time_stop >= ?1 AND time_start <= ?2
             ORDER BY cid ASC, time_start ASC, epg_id ASC",
        )?;
        let rows = stmt
            .query_map(params![from_s, to_s], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, i64>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, i64>(8)?,
                    r.get::<_, i64>(9)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let mut out = Vec::with_capacity(rows.len());
        for (
            epg_id,
            channel_id,
            raw_title,
            description,
            time_start,
            time_stop,
            image_url,
            preview_url,
            can_archive_int,
            available_int,
        ) in rows
        {
            let start_ms = time_start.saturating_mul(1000);
            let end_ms = time_stop.saturating_mul(1000);
            if end_ms < from_ms || start_ms > to_ms {
                continue;
            }
            let title = strip_programme_prefix(&raw_title, locale);
            let raw_art = if !image_url.is_empty() {
                image_url
            } else {
                preview_url
            };
            let cleaned_art = normalize_image_uri(&raw_art);
            let poster_uri = (!cleaned_art.is_empty()).then_some(cleaned_art);
            out.push(EpgProgram {
                id: epg_id,
                channel_id,
                title,
                subtitle: (!description.is_empty()).then_some(description),
                start_ms,
                end_ms,
                poster_uri,
                can_archive: Some(can_archive_int != 0 && available_int != 0),
            });
        }
        Ok(out)
    }

    pub fn channel_day(
        &self,
        cid: &str,
        day_key: &str,
        now_s: i64,
    ) -> Result<Vec<Value>, StoreError> {
        let cid_s = normalize_id(&Value::String(cid.to_owned()));
        if cid_s.is_empty() {
            return Ok(Vec::new());
        }
        let conn = self.conn.lock().expect("SweetStore mutex poisoned");
        let ch: Option<(i64, i64, i64)> = conn
            .query_row(
                "SELECT catchup, catchup_duration, available FROM channels WHERE cid = ?1",
                params![cid_s],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;

        let rows = if let Some((lo, hi)) = day_bounds(day_key) {
            let mut stmt = conn.prepare(
                "SELECT epg_id, cid, title, base_title, description, show_id, season_num,
                        episode_num, time_start, time_stop, day_key, image_url, preview_url,
                        can_archive, available
                 FROM programmes
                 WHERE cid = ?1 AND (
                   (time_start < ?2 AND time_stop > ?3)
                   OR (day_key = ?4 AND time_stop = time_start)
                 )
                 ORDER BY time_start ASC, epg_id ASC",
            )?;
            stmt.query_map(params![cid_s, hi, lo, day_key], map_prog_row)?
                .collect::<Result<Vec<_>, _>>()?
        } else {
            let mut stmt = conn.prepare(
                "SELECT epg_id, cid, title, base_title, description, show_id, season_num,
                        episode_num, time_start, time_stop, day_key, image_url, preview_url,
                        can_archive, available
                 FROM programmes
                 WHERE cid = ?1 AND day_key = ?2
                 ORDER BY time_start ASC, epg_id ASC",
            )?;
            stmt.query_map(params![cid_s, day_key], map_prog_row)?
                .collect::<Result<Vec<_>, _>>()?
        };

        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            let prog_avail = r.available;
            let (arch, ch_avail) = match ch {
                Some((c, cdur, ca)) => (
                    compute_can_archive(c != 0 && ca != 0, cdur, prog_avail, r.time_start, now_s),
                    ca != 0,
                ),
                None => (
                    r.can_archive && prog_avail && r.time_start > 0 && r.time_start <= now_s,
                    true,
                ),
            };
            let live = r.time_start <= now_s && now_s < r.time_stop;
            let playable = arch || (live && ch_avail && prog_avail);
            let preview = if r.image_url.is_empty() {
                &r.preview_url
            } else {
                &r.image_url
            };
            out.push(json!({
                "id": r.epg_id,
                "epg": r.epg_id,
                "cid": r.cid,
                "title": r.title,
                "base_title": r.base_title,
                "description": r.description,
                "show_id": r.show_id,
                "season": r.season_num,
                "episode": r.episode_num,
                "time_start": r.time_start,
                "time_stop": r.time_stop,
                "day_key": r.day_key,
                "preview": preview,
                "image_url": r.image_url,
                "live": live,
                "can_archive": arch,
                "playable_in_archive": arch,
                "playable": playable,
                "available": prog_avail,
            }));
        }
        Ok(out)
    }

    pub fn upsert_title_detail(&self, detail: &Value, now_s: i64) -> Result<(), StoreError> {
        guard_no_sweet_secrets(detail, "title_detail")?;
        let Some(obj) = detail.as_object() else {
            return Ok(());
        };
        if obj.get("ok").and_then(Value::as_bool) == Some(false) {
            return Ok(());
        }
        let tkey = safe_str(obj.get("id"), 64);
        let title = safe_str(obj.get("title"), 200);
        if tkey.is_empty() || title.is_empty() {
            return Ok(());
        }

        let owner_id = obj.get("owner_id").and_then(safe_int).unwrap_or(0);
        let released = obj.get("released").and_then(Value::as_bool) != Some(false);
        let kind = safe_str(obj.get("kind"), 32);
        let kind = if !kind.is_empty() {
            kind
        } else if obj.get("seasons").and_then(Value::as_array).is_some_and(|a| !a.is_empty()) {
            "series".to_owned()
        } else {
            "movie".to_owned()
        };
        let genres = parse_int_list(obj.get("genres"));
        let genres_json = serde_json::to_string(&genres)?;
        let genre_names: Vec<String> = obj
            .get("genre_names")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .map(|x| safe_str(Some(x), 80))
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let countries: Vec<String> = obj
            .get("countries")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .map(|x| match x {
                        Value::String(_) => safe_str(Some(x), 64),
                        Value::Number(n) => n.to_string(),
                        _ => String::new(),
                    })
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();

        let mut seasons_meta = Vec::new();
        let mut ep_rows = Vec::new();
        if let Some(Value::Array(seasons)) = obj.get("seasons") {
            for (si, s) in seasons.iter().enumerate() {
                let Some(s_obj) = s.as_object() else {
                    continue;
                };
                let s_num = s_obj
                    .get("number")
                    .and_then(safe_int)
                    .filter(|n| *n > 0)
                    .unwrap_or(si as i64 + 1);
                let s_id = s_obj.get("id").and_then(safe_int).unwrap_or(0);
                let s_title_raw = safe_str(s_obj.get("title"), 120);
                let s_title = if s_title_raw.is_empty() {
                    format!("Сезон {s_num}")
                } else {
                    s_title_raw
                };
                let s_owner = s_obj.get("owner_id").and_then(safe_int).unwrap_or(owner_id);
                seasons_meta.push(json!({
                    "id": s_id,
                    "number": s_num,
                    "title": s_title,
                    "owner_id": s_owner,
                }));

                if let Some(Value::Array(eps)) = s_obj.get("episodes") {
                    for (ei, ep) in eps.iter().enumerate() {
                        let Some(ep_obj) = ep.as_object() else {
                            continue;
                        };
                        let ep_id = ep_obj
                            .get("episode_id")
                            .or_else(|| ep_obj.get("id"))
                            .and_then(safe_int)
                            .unwrap_or(0);
                        let ep_num = ep_obj
                            .get("number")
                            .and_then(safe_int)
                            .unwrap_or(ei as i64 + 1);
                        let ep_owner = ep_obj.get("owner_id").and_then(safe_int).unwrap_or(s_owner);
                        let ep_key = if ep_id > 0 {
                            ep_id.to_string()
                        } else {
                            format!("s{s_num}:e{ep_num}:{ei}")
                        };
                        ep_rows.push((
                            ep_key,
                            ep_id,
                            s_num,
                            ep_num,
                            safe_str(ep_obj.get("title"), 200),
                            ep_obj.get("duration").and_then(safe_int).unwrap_or(0).max(0),
                            https_url(
                                ep_obj
                                    .get("preview")
                                    .or_else(|| ep_obj.get("preview_url"))
                                    .or_else(|| ep_obj.get("image_url")),
                                400,
                            ),
                            ep_owner,
                            safe_str(ep_obj.get("vod_url"), 400),
                            safe_str(ep_obj.get("cid"), 32),
                            safe_str(ep_obj.get("epg").or_else(|| ep_obj.get("epg_id")), 32),
                            ep_obj
                                .get("start")
                                .or_else(|| ep_obj.get("time_start"))
                                .map(normalize_timestamp)
                                .unwrap_or(0),
                            ep_obj
                                .get("stop")
                                .or_else(|| ep_obj.get("time_stop"))
                                .map(normalize_timestamp)
                                .unwrap_or(0),
                            ep_obj
                                .get("coming_soon")
                                .and_then(Value::as_bool)
                                .unwrap_or(false),
                            safe_str(ep_obj.get("release_date"), 32),
                        ));
                    }
                }
            }
        }

        let mut conn = self.conn.lock().expect("SweetStore mutex poisoned");
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO titles(
               title_key, kind, title, subtitle, description, poster, banner, wide_art,
               year, duration, imdb, age_rating, genres_json, genre_names_json,
               countries_json, seasons_meta_json, owner_id, released, vod_url,
               seasons_count, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21)
             ON CONFLICT(title_key) DO UPDATE SET
               kind=excluded.kind, title=excluded.title, subtitle=excluded.subtitle,
               description=excluded.description, poster=excluded.poster, banner=excluded.banner,
               wide_art=excluded.wide_art, year=excluded.year, duration=excluded.duration,
               imdb=excluded.imdb, age_rating=excluded.age_rating, genres_json=excluded.genres_json,
               genre_names_json=excluded.genre_names_json, countries_json=excluded.countries_json,
               seasons_meta_json=excluded.seasons_meta_json, owner_id=excluded.owner_id,
               released=excluded.released, vod_url=excluded.vod_url,
               seasons_count=excluded.seasons_count, updated_at=excluded.updated_at",
            params![
                tkey,
                kind,
                title,
                safe_str(obj.get("subtitle"), 200),
                safe_str(obj.get("description"), 2000),
                safe_str(obj.get("poster"), 400),
                safe_str(obj.get("banner"), 400),
                safe_str(obj.get("wide_art"), 400),
                obj.get("year").and_then(safe_int).unwrap_or(0),
                obj.get("duration").and_then(safe_int).unwrap_or(0),
                obj.get("imdb").map(|v| safe_float(v, 0.0)).unwrap_or(0.0),
                safe_str(obj.get("age_rating"), 32),
                genres_json,
                serde_json::to_string(&genre_names)?,
                serde_json::to_string(&countries)?,
                serde_json::to_string(&seasons_meta)?,
                owner_id,
                i64::from(released),
                if released {
                    safe_str(obj.get("vod_url"), 400)
                } else {
                    String::new()
                },
                seasons_meta.len() as i64,
                now_s,
            ],
        )?;

        tx.execute("DELETE FROM episodes WHERE title_key = ?1", params![tkey])?;
        if !ep_rows.is_empty() {
            let mut ep_stmt = tx.prepare(
                "INSERT INTO episodes(
                   title_key, ep_key, ep_id, season_num, episode_num, title,
                   duration, preview, owner_id, vod_url, cid, epg_id,
                   time_start, time_stop, coming_soon, release_date
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
            )?;
            for ep in ep_rows {
                ep_stmt.execute(params![
                    tkey,
                    ep.0,
                    ep.1,
                    ep.2,
                    ep.3,
                    ep.4,
                    ep.5,
                    ep.6,
                    ep.7,
                    ep.8,
                    ep.9,
                    ep.10,
                    ep.11,
                    ep.12,
                    i64::from(ep.13),
                    ep.14,
                ])?;
            }
        }
        tx.execute(
            "INSERT INTO search_index(norm_key, entity_type, entity_id, display_title, rank_boost)
             VALUES (?1, 'title', ?2, ?3, 50)
             ON CONFLICT(entity_type, entity_id) DO UPDATE SET
               norm_key=excluded.norm_key, display_title=excluded.display_title",
            params![title.to_lowercase(), tkey, title],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn get_title_detail(&self, title_key: &str) -> Result<Option<Value>, StoreError> {
        let tkey = safe_str(Some(&Value::String(title_key.to_owned())), 64);
        if tkey.is_empty() {
            return Ok(None);
        }
        let conn = self.conn.lock().expect("SweetStore mutex poisoned");
        let row = conn
            .query_row(
                "SELECT title_key, kind, title, subtitle, description, poster, banner, wide_art,
                        year, duration, imdb, age_rating, genres_json, genre_names_json,
                        countries_json, seasons_meta_json, owner_id, released, vod_url
                 FROM titles WHERE title_key = ?1",
                params![tkey],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, String>(6)?,
                        r.get::<_, String>(7)?,
                        r.get::<_, i64>(8)?,
                        r.get::<_, i64>(9)?,
                        r.get::<_, f64>(10)?,
                        r.get::<_, String>(11)?,
                        r.get::<_, String>(12)?,
                        r.get::<_, String>(13)?,
                        r.get::<_, String>(14)?,
                        r.get::<_, String>(15)?,
                        r.get::<_, i64>(16)?,
                        r.get::<_, i64>(17)?,
                        r.get::<_, String>(18)?,
                    ))
                },
            )
            .optional()?;
        let Some(r) = row else {
            return Ok(None);
        };

        let mut ep_stmt = conn.prepare(
            "SELECT ep_id, season_num, episode_num, title, duration, preview, owner_id,
                    vod_url, coming_soon, release_date
             FROM episodes
             WHERE title_key = ?1
             ORDER BY season_num ASC, episode_num ASC, ep_id ASC, ep_key ASC",
        )?;
        let eps = ep_stmt
            .query_map(params![tkey], |e| {
                Ok((
                    e.get::<_, i64>(0)?,
                    e.get::<_, i64>(1)?,
                    e.get::<_, i64>(2)?,
                    e.get::<_, String>(3)?,
                    e.get::<_, i64>(4)?,
                    e.get::<_, String>(5)?,
                    e.get::<_, i64>(6)?,
                    e.get::<_, String>(7)?,
                    e.get::<_, i64>(8)?,
                    e.get::<_, String>(9)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let seasons_meta: Vec<Value> = serde_json::from_str(&r.15).unwrap_or_default();
        let mut seasons_by_num: BTreeMap<i64, Map<String, Value>> = BTreeMap::new();
        for sm in seasons_meta {
            if let Some(s_obj) = sm.as_object() {
                let snum = s_obj.get("number").and_then(safe_int).unwrap_or(1);
                let mut m = Map::new();
                m.insert(
                    "id".to_owned(),
                    json!(s_obj.get("id").and_then(safe_int).unwrap_or(0)),
                );
                m.insert("number".to_owned(), json!(snum));
                m.insert(
                    "title".to_owned(),
                    json!(
                        s_obj
                            .get("title")
                            .and_then(Value::as_str)
                            .unwrap_or("Сезон")
                    ),
                );
                m.insert(
                    "owner_id".to_owned(),
                    json!(s_obj.get("owner_id").and_then(safe_int).unwrap_or(r.16)),
                );
                m.insert("episodes".to_owned(), Value::Array(Vec::new()));
                seasons_by_num.insert(snum, m);
            }
        }
        for ep in eps {
            if ep.1 > 0 {
                let season = seasons_by_num.entry(ep.1).or_insert_with(|| {
                    let mut m = Map::new();
                    m.insert("id".to_owned(), json!(0));
                    m.insert("number".to_owned(), json!(ep.1));
                    m.insert("title".to_owned(), json!(format!("Сезон {}", ep.1)));
                    m.insert("owner_id".to_owned(), json!(r.16));
                    m.insert("episodes".to_owned(), Value::Array(Vec::new()));
                    m
                });
                if let Some(Value::Array(arr)) = season.get_mut("episodes") {
                    arr.push(json!({
                        "id": ep.0,
                        "episode_id": ep.0,
                        "number": ep.2,
                        "title": ep.3,
                        "duration": ep.4,
                        "preview": ep.5,
                        "owner_id": ep.6,
                        "vod_url": ep.7,
                        "coming_soon": ep.8 != 0,
                        "release_date": ep.9,
                    }));
                }
            }
        }

        let sorted_seasons: Vec<Value> = seasons_by_num
            .into_values()
            .map(Value::Object)
            .collect();
        let released = r.17 != 0;
        let genres: Value = serde_json::from_str(&r.12).unwrap_or_else(|_| json!([]));
        let genre_names: Value = serde_json::from_str(&r.13).unwrap_or_else(|_| json!([]));
        let countries: Value = serde_json::from_str(&r.14).unwrap_or_else(|_| json!([]));

        Ok(Some(json!({
            "ok": true,
            "id": r.0,
            "kind": r.1,
            "title": r.2,
            "subtitle": r.3,
            "description": r.4,
            "poster": r.5,
            "banner": r.6,
            "wide_art": if r.7.is_empty() { &r.6 } else { &r.7 },
            "year": r.8,
            "duration": r.9,
            "imdb": r.10,
            "age_rating": r.11,
            "genres": genres,
            "genre_names": genre_names,
            "countries": countries,
            "owner_id": r.16,
            "released": released,
            "vod_url": if released { &r.18 } else { "" },
            "seasons_count": sorted_seasons.len(),
            "seasons": sorted_seasons,
        })))
    }

    pub fn upsert_collection(
        &self,
        col_id: &str,
        title: &str,
        kind: &str,
        items: &Value,
        now_s: i64,
    ) -> Result<(), StoreError> {
        guard_no_sweet_secrets(&json!({ "col_id": col_id, "title": title, "items": items }), "collection")?;
        let items_json = serde_json::to_string(items)?;
        let conn = self.conn.lock().expect("SweetStore mutex poisoned");
        conn.execute(
            "INSERT INTO collections(col_id, title, kind, items_json, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(col_id) DO UPDATE SET
               title=excluded.title, kind=excluded.kind, items_json=excluded.items_json,
               updated_at=excluded.updated_at",
            params![col_id, title, kind, items_json, now_s],
        )?;
        Ok(())
    }

    pub fn get_collection(&self, col_id: &str) -> Result<Option<Value>, StoreError> {
        let conn = self.conn.lock().expect("SweetStore mutex poisoned");
        let row = conn
            .query_row(
                "SELECT col_id, title, kind, items_json, updated_at FROM collections WHERE col_id = ?1",
                params![col_id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, i64>(4)?,
                    ))
                },
            )
            .optional()?;
        let Some((id, title, kind, items_json, updated_at)) = row else {
            return Ok(None);
        };
        let items: Value = serde_json::from_str(&items_json)?;
        Ok(Some(json!({
            "col_id": id,
            "title": title,
            "kind": kind,
            "items": items,
            "updated_at": updated_at,
        })))
    }

    pub fn put_swr(
        &self,
        key: &str,
        value: &Value,
        ttl_s: f64,
        now_s: f64,
    ) -> Result<(), StoreError> {
        let pair = json!({ key: value });
        guard_no_sweet_secrets(&pair, "swr_cache")?;
        let raw = serde_json::to_vec(value)?;
        let blob = zstd::stream::encode_all(raw.as_slice(), 1)?;
        let size_bytes = blob.len() as i64;
        let conn = self.conn.lock().expect("SweetStore mutex poisoned");
        conn.execute(
            "INSERT INTO swr_cache(key, payload, size_bytes, fetched_at, ttl_s, last_used_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(key) DO UPDATE SET
               payload=excluded.payload, size_bytes=excluded.size_bytes,
               fetched_at=excluded.fetched_at, ttl_s=excluded.ttl_s,
               last_used_at=excluded.last_used_at",
            params![key, blob, size_bytes, now_s, ttl_s, now_s],
        )?;
        enforce_swr_bounds(&conn, MAX_SWR_CACHE_ROWS, MAX_SWR_CACHE_BYTES)?;
        Ok(())
    }

    pub fn swr_cache_stats(&self) -> Result<(usize, usize), StoreError> {
        let conn = self.conn.lock().expect("SweetStore mutex poisoned");
        let (rows, bytes): (i64, i64) = conn.query_row(
            "SELECT COUNT(*), COALESCE(SUM(size_bytes), 0) FROM swr_cache",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok((rows.max(0) as usize, bytes.max(0) as usize))
    }

    pub fn delete_swr_prefix(&self, prefix: &str) -> Result<usize, StoreError> {
        let pattern = format!("{prefix}%");
        let conn = self.conn.lock().expect("SweetStore mutex poisoned");
        let n = conn.execute("DELETE FROM swr_cache WHERE key LIKE ?1", params![pattern])?;
        Ok(n)
    }

    pub fn record_epg_day_fetched(
        &self,
        cid: &str,
        day_key: &str,
        fetched_at_s: i64,
    ) -> Result<(), StoreError> {
        let meta_key = format!("epg_day:{cid}:{day_key}");
        let conn = self.conn.lock().expect("SweetStore mutex poisoned");
        conn.execute(
            "INSERT INTO meta(key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![meta_key, fetched_at_s.to_string()],
        )?;
        Ok(())
    }

    pub fn get_epg_day_fetched_at(
        &self,
        cid: &str,
        day_key: &str,
    ) -> Result<Option<i64>, StoreError> {
        let meta_key = format!("epg_day:{cid}:{day_key}");
        let conn = self.conn.lock().expect("SweetStore mutex poisoned");
        let val: Option<String> = conn
            .query_row(
                "SELECT value FROM meta WHERE key = ?1",
                params![meta_key],
                |r| r.get(0),
            )
            .optional()?;
        Ok(val.and_then(|s| s.parse::<i64>().ok()))
    }

    pub fn clear_epg_day_metadata(&self) -> Result<(), StoreError> {
        let conn = self.conn.lock().expect("SweetStore mutex poisoned");
        conn.execute("DELETE FROM meta WHERE key LIKE 'epg_day:%'", [])?;
        Ok(())
    }

    pub fn get_swr(
        &self,
        key: &str,
        max_age_s: f64,
        now_s: f64,
    ) -> Result<Option<SwrHit>, StoreError> {
        let conn = self.conn.lock().expect("SweetStore mutex poisoned");
        let row: Option<(Vec<u8>, f64, f64)> = conn
            .query_row(
                "SELECT payload, fetched_at, ttl_s FROM swr_cache WHERE key = ?1",
                params![key],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((blob, fetched_at, ttl_s)) = row else {
            return Ok(None);
        };
        let age_s = now_s - fetched_at;
        if age_s > max_age_s {
            return Ok(None);
        }
        let stale = age_s < 0.0 || age_s > ttl_s;
        let Ok(raw) = zstd::stream::decode_all(blob.as_slice()) else {
            return Ok(None);
        };
        let Ok(data) = serde_json::from_slice(&raw) else {
            return Ok(None);
        };
        conn.execute(
            "UPDATE swr_cache SET last_used_at = ?1 WHERE key = ?2",
            params![now_s, key],
        )?;
        Ok(Some(SwrHit {
            data,
            stale,
            fetched_at,
            age_s: age_s.max(0.0),
        }))
    }

    pub fn search_channels(
        &self,
        query: &str,
        available_only: bool,
    ) -> Result<Vec<Value>, StoreError> {
        let q = safe_str(Some(&Value::String(query.to_owned())), 120).to_lowercase();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        let like = format!("%{q}%");
        let conn = self.conn.lock().expect("SweetStore mutex poisoned");
        let mut sql = String::from(
            "SELECT c.cid, c.name, c.number, c.slug, c.icon_url, c.catchup, c.catchup_duration, c.available
             FROM channels c
             JOIN search_index s ON s.entity_type = 'channel' AND s.entity_id = c.cid
             WHERE s.norm_key LIKE ?1",
        );
        if available_only {
            sql.push_str(" AND c.available = 1");
        }
        sql.push_str(" ORDER BY c.available DESC, c.number ASC, c.name ASC");
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt
            .query_map(params![like], |r| {
                Ok(json!({
                    "cid": r.get::<_, String>(0)?,
                    "name": r.get::<_, String>(1)?,
                    "number": r.get::<_, i64>(2)?,
                    "slug": r.get::<_, String>(3)?,
                    "icon_url": r.get::<_, String>(4)?,
                    "catchup": r.get::<_, i64>(5)? != 0,
                    "catchup_duration": r.get::<_, i64>(6)?,
                    "available": r.get::<_, i64>(7)? != 0,
                }))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn purge_expired(&self, now_s: i64, keep_days: i64) -> Result<usize, StoreError> {
        let cutoff = now_s - keep_days.max(1) * 86_400;
        let conn = self.conn.lock().expect("SweetStore mutex poisoned");
        let n_prog = conn.execute(
            "DELETE FROM programmes WHERE time_stop < ?1",
            params![cutoff],
        )?;
        let n_swr = conn.execute(
            "DELETE FROM swr_cache WHERE (?1 - fetched_at) > MAX(ttl_s * 12.0, 43200.0)",
            params![now_s as f64],
        )?;
        Ok(n_prog + n_swr)
    }

    /// Atomically wipe all catalog tables on sign-out.
    pub fn clear(&self) -> Result<(), StoreError> {
        let mut conn = self.conn.lock().expect("SweetStore mutex poisoned");
        let tx = conn.transaction()?;
        for tbl in ALL_TABLES {
            tx.execute(&format!("DELETE FROM {tbl}"), [])?;
        }
        tx.execute(
            "INSERT INTO meta(key, value) VALUES ('schema_version', ?1)",
            params![SCHEMA_VERSION],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Return row counts across all 9 tables (useful for verifying sign-out wipe).
    pub fn table_row_counts(&self) -> Result<HashMap<String, i64>, StoreError> {
        let conn = self.conn.lock().expect("SweetStore mutex poisoned");
        let mut counts = HashMap::new();
        for tbl in ALL_TABLES {
            let count: i64 =
                conn.query_row(&format!("SELECT COUNT(*) FROM {tbl}"), [], |r| r.get(0))?;
            counts.insert((*tbl).to_owned(), count);
        }
        Ok(counts)
    }
}

fn enforce_swr_bounds(
    conn: &Connection,
    max_rows: usize,
    max_bytes: usize,
) -> Result<(), StoreError> {
    let (mut rows, mut total_bytes): (i64, i64) = conn.query_row(
        "SELECT COUNT(*), COALESCE(SUM(size_bytes), 0) FROM swr_cache",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if (rows as usize) <= max_rows && (total_bytes as usize) <= max_bytes {
        return Ok(());
    }
    let mut stmt = conn.prepare(
        "SELECT key, size_bytes FROM swr_cache ORDER BY last_used_at ASC, key ASC",
    )?;
    let victims: Vec<(String, i64)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    drop(stmt);
    for (key, sz) in victims {
        if (rows as usize) <= max_rows && (total_bytes as usize) <= max_bytes {
            break;
        }
        conn.execute("DELETE FROM swr_cache WHERE key = ?1", params![key])?;
        rows -= 1;
        total_bytes = (total_bytes - sz).max(0);
    }
    Ok(())
}

fn set_meta(tx: &Transaction<'_>, key: &str, value: &str) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO meta(key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![key, value],
    )?;
    Ok(())
}

fn upsert_prog_rows(
    tx: &Transaction<'_>,
    progs: &[NormalizedProgramme],
    source: &str,
    now_s: i64,
) -> Result<(), StoreError> {
    let mut stmt = tx.prepare(
        "INSERT INTO programmes(
           cid, epg_id, title, base_title, description, show_id,
           season_num, episode_num, time_start, time_stop, day_key,
           image_url, preview_url, can_archive, available, source, updated_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
         ON CONFLICT(cid, epg_id) DO UPDATE SET
           title=CASE WHEN excluded.title != '' THEN excluded.title ELSE programmes.title END,
           base_title=CASE WHEN excluded.base_title != '' THEN excluded.base_title ELSE programmes.base_title END,
           description=CASE WHEN excluded.description != '' THEN excluded.description ELSE programmes.description END,
           show_id=CASE WHEN excluded.show_id != '' THEN excluded.show_id ELSE programmes.show_id END,
           season_num=CASE WHEN excluded.season_num > 0 THEN excluded.season_num ELSE programmes.season_num END,
           episode_num=CASE WHEN excluded.episode_num > 0 THEN excluded.episode_num ELSE programmes.episode_num END,
           time_start=CASE WHEN excluded.time_start > 0 THEN excluded.time_start ELSE programmes.time_start END,
           time_stop=CASE WHEN excluded.time_stop > 0 THEN excluded.time_stop ELSE programmes.time_stop END,
           day_key=CASE WHEN excluded.day_key != '' THEN excluded.day_key ELSE programmes.day_key END,
           image_url=CASE WHEN excluded.image_url != '' THEN excluded.image_url ELSE programmes.image_url END,
           preview_url=CASE WHEN excluded.preview_url != '' THEN excluded.preview_url ELSE programmes.preview_url END,
           can_archive=MAX(programmes.can_archive, excluded.can_archive),
           available=excluded.available,
           source=excluded.source,
           updated_at=excluded.updated_at",
    )?;
    for pr in progs {
        stmt.execute(params![
            pr.cid,
            pr.epg_id,
            pr.title,
            pr.base_title,
            pr.description,
            pr.show_id,
            pr.season_num,
            pr.episode_num,
            pr.time_start,
            pr.time_stop,
            pr.day_key,
            pr.image_url,
            pr.preview_url,
            i64::from(pr.can_archive),
            i64::from(pr.available),
            source,
            now_s,
        ])?;
    }
    Ok(())
}

fn map_prog_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<NormalizedProgramme> {
    Ok(NormalizedProgramme {
        epg_id: r.get(0)?,
        cid: r.get(1)?,
        title: r.get(2)?,
        base_title: r.get(3)?,
        description: r.get(4)?,
        show_id: r.get(5)?,
        season_num: r.get(6)?,
        episode_num: r.get(7)?,
        time_start: r.get(8)?,
        time_stop: r.get(9)?,
        day_key: r.get(10)?,
        image_url: r.get(11)?,
        preview_url: r.get(12)?,
        can_archive: r.get::<_, i64>(13)? != 0,
        available: r.get::<_, i64>(14)? != 0,
    })
}
