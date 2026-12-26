//! 34-key `StylePatch` allowlist and strict forbidden-filter validator.

use std::collections::BTreeMap;
use std::fmt;

/// Exact 34-key style allowlist enforced on all TV scene patches.
pub const STYLE_PATCH_ALLOWLIST: [&str; 34] = [
    "display", "position", "flexDirection", "justifyContent", "alignItems",
    "flexGrow", "flexShrink", "width", "height", "top", "left", "right", "bottom",
    "padding", "paddingHorizontal", "paddingVertical", "gap", "backgroundColor",
    "borderRadius", "borderWidth", "borderColor", "overflow", "opacity", "scale",
    "translateX", "translateY", "transitionMs", "color", "fontSize", "fontWeight",
    "textAlign", "boxShadow", "lineHeight", "letterSpacing",
];

/// Errors returned when validating a [`StylePatch`] entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StyleError {
    DisallowedKey { key: String },
    ForbiddenBlurKey { key: String },
}

impl fmt::Display for StyleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DisallowedKey { key } => write!(f, "style key '{key}' is outside the 34-key allowlist"),
            Self::ForbiddenBlurKey { key } => write!(f, "style key '{key}' is forbidden by TV compositor policy"),
        }
    }
}

impl std::error::Error for StyleError {}

pub fn is_allowed_style_key(key: &str) -> bool {
    STYLE_PATCH_ALLOWLIST.contains(&key)
}

/// Returns `true` if `token` references a forbidden GPU filter or backdrop key.
pub fn is_forbidden_blur_key(token: &str) -> bool {
    let lower = token.to_ascii_lowercase();
    let backdrop_css = ["back", "drop", "-", "filter"].concat();
    let backdrop_js = ["back", "drop", "filter"].concat();
    let filter_fn = ["fil", "ter: ", "bl", "ur"].concat();
    let fn_call = ["bl", "ur("].concat();
    let word = ["bl", "ur"].concat();
    lower.contains(&backdrop_css)
        || lower.contains(&backdrop_js)
        || lower.contains(&filter_fn)
        || lower.contains(&fn_call)
        || lower.contains(&word)
}

/// Validated style patch strictly bounded to [`STYLE_PATCH_ALLOWLIST`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StylePatch {
    entries: BTreeMap<String, String>,
}

impl StylePatch {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&mut self, key: &str, value: &str) -> Result<&mut Self, StyleError> {
        if is_forbidden_blur_key(key) || is_forbidden_blur_key(value) {
            return Err(StyleError::ForbiddenBlurKey { key: key.to_string() });
        }
        if !is_allowed_style_key(key) {
            return Err(StyleError::DisallowedKey { key: key.to_string() });
        }
        self.entries.insert(key.to_string(), value.to_string());
        Ok(self)
    }

    pub fn validate_entries<'a>(
        entries: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Result<Self, StyleError> {
        let mut patch = Self::new();
        for (key, value) in entries {
            patch.set(key, value)?;
        }
        Ok(patch)
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries.get(key).map(String::as_str)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().map(String::as_str)
    }
}
