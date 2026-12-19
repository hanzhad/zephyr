use std::sync::OnceLock;

use regex::Regex;
use serde_json::{Map, Value};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("secret refused in {field}")]
pub struct SecretRefused {
    pub field: String,
}

const SECRET_TOKENS: &[&str] = &[
    "token",
    "tokens",
    "password",
    "passwords",
    "passwd",
    "secret",
    "secrets",
    "cookie",
    "cookies",
    "authorization",
    "bearer",
    "auth",
    "credential",
    "credentials",
];

const SECRET_JOINED: &[&str] = &[
    "accesstoken",
    "refreshtoken",
    "idtoken",
    "apikey",
    "clientsecret",
    "setcookie",
    "bearertoken",
];

const NON_SECRET_KEYS: &[&str] = &[
    "available_without_auth",
    "without_auth",
    "no_auth",
    "requires_auth",
    "require_auth",
    "auth_required",
    "needs_auth",
    "need_auth",
];

struct SecretRegexSet {
    patterns: Vec<Regex>,
    camel_re: Regex,
    non_alnum_re: Regex,
}

fn regexes() -> &'static SecretRegexSet {
    static SET: OnceLock<SecretRegexSet> = OnceLock::new();
    SET.get_or_init(|| {
        let raw_patterns = [
            r"AIza[0-9A-Za-z_-]{8,}",
            r"GOCSPX-[0-9A-Za-z_-]{6,}",
            r"(?i)\bBearer\s+[A-Za-z0-9._~+/=-]{4,}",
            r"ya29\.[0-9A-Za-z_-]{6,}",
            r"1//[0-9A-Za-z_-]{10,}",
            r"[0-9]{6,}-[0-9a-zA-Z_-]+\.apps\.googleusercontent\.com",
            r"eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}(?:\.[A-Za-z0-9_-]+)?",
            r#"(?i)\b(?:refresh_token|access_token|client_secret)\s*[:=]\s*["']?[A-Za-z0-9._~+/=-]{6,}["']?"#,
            r"(?i)\b(?:authorization|cookie)\s*:\s*\S+",
            r"(?i)(?:^|[?&;\s,])(?:token|access_token|refresh_token|id_token|api[_-]?key|client_secret|password|passwd|secret|cookie|auth|authorization)\s*=\s*[^\s&]+",
            r#"(?i)(?:https?://[^\s"'<>]*)?(?:(?:movie|tv)service/getlink|/getlink)(?:\.json)?\b(?:[?#][^\s"'<>]*)?"#,
        ];
        let patterns = raw_patterns
            .iter()
            .map(|p| Regex::new(p).expect("valid secret regex"))
            .collect();
        SecretRegexSet {
            patterns,
            camel_re: Regex::new(r"([a-z0-9])([A-Z])").expect("valid camel regex"),
            non_alnum_re: Regex::new(r"[^a-z0-9]+").expect("valid non-alnum regex"),
        }
    })
}

pub fn is_sensitive_field_name(key: &str) -> bool {
    let set = regexes();
    let expanded = set.camel_re.replace_all(key, "${1}_${2}").to_lowercase();
    let tokens: Vec<&str> = set
        .non_alnum_re
        .split(&expanded)
        .filter(|tok| !tok.is_empty())
        .collect();
    if tokens.is_empty() {
        return false;
    }
    let underscore_joined = tokens.join("_");
    if NON_SECRET_KEYS.contains(&underscore_joined.as_str()) {
        return false;
    }
    if tokens.iter().any(|tok| SECRET_TOKENS.contains(tok)) {
        return true;
    }
    let compact = tokens.concat();
    SECRET_JOINED.contains(&compact.as_str())
}

pub fn contains_secret_pattern(text: &str) -> bool {
    if text.is_empty() {
        return false;
    }
    regexes().patterns.iter().any(|rx| rx.is_match(text))
}

pub fn redact_secret_patterns(text: &str, replacement: Option<&str>) -> String {
    if text.is_empty() {
        return String::new();
    }
    let rep = replacement.unwrap_or("[REDACTED]");
    let mut result = text.to_owned();
    for rx in &regexes().patterns {
        result = rx.replace_all(&result, rep).into_owned();
    }
    result
}

pub fn sanitize_onboarding_input(input: &Value) -> Value {
    match input {
        Value::String(s) => Value::String(redact_secret_patterns(s, None)),
        Value::Array(arr) => Value::Array(arr.iter().map(sanitize_onboarding_input).collect()),
        Value::Object(map) => {
            let mut out = Map::with_capacity(map.len());
            for (key, val) in map {
                if is_sensitive_field_name(key) && matches!(val, Value::String(s) if !s.is_empty())
                {
                    out.insert(key.clone(), Value::String("[REDACTED]".to_owned()));
                } else {
                    out.insert(key.clone(), sanitize_onboarding_input(val));
                }
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

pub fn contains_secret_in_value(value: &Value) -> bool {
    contains_secret_in_value_depth(value, 0)
}

fn contains_secret_in_value_depth(value: &Value, depth: usize) -> bool {
    if depth > 32 {
        return true;
    }
    match value {
        Value::String(s) => contains_secret_pattern(s),
        Value::Array(arr) => arr
            .iter()
            .any(|item| contains_secret_in_value_depth(item, depth + 1)),
        Value::Object(map) => {
            for (k, v) in map {
                if !v.is_boolean() && is_sensitive_field_name(k) {
                    return true;
                }
                if contains_secret_in_value_depth(v, depth + 1) {
                    return true;
                }
            }
            false
        }
        _ => false,
    }
}

pub fn guard_no_secrets(value: &Value, field: &str) -> Result<(), SecretRefused> {
    if contains_secret_in_value(value) {
        Err(SecretRefused {
            field: field.to_owned(),
        })
    } else {
        Ok(())
    }
}
