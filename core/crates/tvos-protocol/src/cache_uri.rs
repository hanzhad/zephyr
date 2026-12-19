const CACHE_SCHEME: &str = "cache://";

struct PalettePair {
    bg1: &'static str,
    bg2: &'static str,
    accent: &'static str,
}

const PALETTE: &[PalettePair] = &[
    PalettePair {
        bg1: "#152238",
        bg2: "#0B1320",
        accent: "#00D2C6",
    },
    PalettePair {
        bg1: "#231942",
        bg2: "#120D24",
        accent: "#FFC857",
    },
    PalettePair {
        bg1: "#1B2A4A",
        bg2: "#0E172B",
        accent: "#38BDF8",
    },
    PalettePair {
        bg1: "#2D1B2E",
        bg2: "#160D17",
        accent: "#FB7185",
    },
    PalettePair {
        bg1: "#142B27",
        bg2: "#0A1715",
        accent: "#34D399",
    },
    PalettePair {
        bg1: "#2B2118",
        bg2: "#17110C",
        accent: "#F59E0B",
    },
    PalettePair {
        bg1: "#1E243B",
        bg2: "#0F1322",
        accent: "#A78BFA",
    },
    PalettePair {
        bg1: "#2B1920",
        bg2: "#160B10",
        accent: "#FF3D3D",
    },
];

fn hash_string(input: &str) -> u32 {
    let mut hash: u32 = 2_166_136_261;
    for unit in input.encode_utf16() {
        hash ^= unit as u32;
        hash = hash.wrapping_mul(16_777_619);
    }
    hash
}

fn escape_xml(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn strip_image_ext(raw_id: &str) -> &str {
    let lower = raw_id.to_ascii_lowercase();
    for ext in [".webp", ".png", ".jpeg", ".jpg", ".svg"] {
        if lower.ends_with(ext) {
            return &raw_id[..raw_id.len() - ext.len()];
        }
    }
    raw_id
}

fn strip_known_prefix(s: &str) -> &str {
    let lower = s.to_ascii_lowercase();
    for prefix in ["ch_", "vod_", "show_", "yt_", "ep_"] {
        if lower.starts_with(prefix) {
            return &s[prefix.len()..];
        }
    }
    s
}

fn label_from_id(raw_id: &str) -> String {
    let without_ext = strip_image_ext(raw_id);
    let stripped = strip_known_prefix(without_ext);
    let cleaned: String = stripped
        .chars()
        .map(|c| if c == '_' || c == '-' { ' ' } else { c })
        .collect();
    let trimmed = cleaned.trim();
    let base = if !trimmed.is_empty() {
        trimmed
    } else if !without_ext.is_empty() {
        without_ext
    } else {
        "TV"
    };
    base.chars().take(12).collect::<String>().to_uppercase()
}

fn monogram_from_label(label: &str) -> String {
    let words: Vec<&str> = label.split_whitespace().collect();
    if words.len() >= 2 {
        let a = words[0].chars().next().unwrap_or('T');
        let b = words[1].chars().next().unwrap_or('V');
        return format!("{a}{b}").to_uppercase();
    }
    label.chars().take(3).collect::<String>().to_uppercase()
}

fn build_logo_svg(id: &str, pair: &PalettePair) -> String {
    let label = escape_xml(&monogram_from_label(&label_from_id(id)));
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="160" height="90" viewBox="0 0 160 90"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0%" stop-color="{}"/><stop offset="100%" stop-color="{}"/></linearGradient></defs><rect width="160" height="90" rx="14" fill="url(#g)"/><rect x="2" y="2" width="156" height="86" rx="12" fill="none" stroke="{}" stroke-opacity="0.45" stroke-width="2"/><circle cx="30" cy="45" r="10" fill="{}" fill-opacity="0.22"/><circle cx="30" cy="45" r="4" fill="{}"/><text x="92" y="53" text-anchor="middle" font-family="system-ui,sans-serif" font-size="26" font-weight="700" fill="#F2F3F5">{}</text></svg>"##,
        pair.bg1, pair.bg2, pair.accent, pair.accent, pair.accent, label
    )
}

fn build_poster_svg(id: &str, pair: &PalettePair) -> String {
    let label = escape_xml(&label_from_id(id));
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="300" height="450" viewBox="0 0 300 450"><defs><linearGradient id="g" x1="0" y1="0" x2="0.8" y2="1"><stop offset="0%" stop-color="{}"/><stop offset="100%" stop-color="{}"/></linearGradient></defs><rect width="300" height="450" rx="18" fill="url(#g)"/><circle cx="240" cy="80" r="95" fill="{}" fill-opacity="0.14"/><circle cx="60" cy="340" r="110" fill="{}" fill-opacity="0.09"/><rect x="24" y="346" width="64" height="5" rx="2.5" fill="{}"/><text x="24" y="392" font-family="system-ui,sans-serif" font-size="24" font-weight="700" fill="#F2F3F5">{}</text></svg>"##,
        pair.bg1, pair.bg2, pair.accent, pair.accent, pair.accent, label
    )
}

fn build_thumb_svg(id: &str, pair: &PalettePair) -> String {
    let label = escape_xml(&label_from_id(id));
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="320" height="180" viewBox="0 0 320 180"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0%" stop-color="{}"/><stop offset="100%" stop-color="{}"/></linearGradient></defs><rect width="320" height="180" rx="14" fill="url(#g)"/><circle cx="265" cy="36" r="64" fill="{}" fill-opacity="0.16"/><rect x="20" y="128" width="44" height="4" rx="2" fill="{}"/><text x="20" y="156" font-family="system-ui,sans-serif" font-size="18" font-weight="700" fill="#F2F3F5">{}</text></svg>"##,
        pair.bg1, pair.bg2, pair.accent, pair.accent, label
    )
}

fn encode_uri_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for &b in input.as_bytes() {
        let is_unreserved = matches!(
            b,
            b'A'..=b'Z'
                | b'a'..=b'z'
                | b'0'..=b'9'
                | b'-'
                | b'_'
                | b'.'
                | b'!'
                | b'~'
                | b'*'
                | b'\''
                | b'('
                | b')'
        );
        if is_unreserved {
            out.push(b as char);
        } else {
            out.push('%');
            let hi = b >> 4;
            let lo = b & 0x0f;
            out.push(char::from(if hi < 10 { b'0' + hi } else { b'A' + (hi - 10) }));
            out.push(char::from(if lo < 10 { b'0' + lo } else { b'A' + (lo - 10) }));
        }
    }
    out
}

pub fn build_placeholder_svg(raw_path: &str) -> String {
    let clean = raw_path.trim_start_matches('/');
    let (kind, id) = match clean.find('/') {
        Some(idx) => (clean[..idx].to_ascii_lowercase(), &clean[idx + 1..]),
        None => ("thumb".to_owned(), clean),
    };
    let pair = &PALETTE[(hash_string(&format!("{kind}/{id}")) as usize) % PALETTE.len()];
    match kind.as_str() {
        "logo" => build_logo_svg(id, pair),
        "poster" => build_poster_svg(id, pair),
        _ => build_thumb_svg(id, pair),
    }
}

pub fn resolve_cache_uri(uri: &str, base_http_url: Option<&str>) -> String {
    if uri.is_empty() {
        return String::new();
    }

    if uri.starts_with("http://")
        || uri.starts_with("https://")
        || uri.starts_with("data:")
        || uri.starts_with("blob:")
    {
        return uri.to_owned();
    }

    if !uri.starts_with(CACHE_SCHEME) {
        return uri.to_owned();
    }

    let raw_path = uri[CACHE_SCHEME.len()..].trim_start_matches('/');
    if raw_path.is_empty() {
        return String::new();
    }

    if let Some(base) = base_http_url
        && !base.trim().is_empty()
    {
        let clean_base = base.trim().trim_end_matches('/');
        return format!("{clean_base}/cache/{raw_path}");
    }

    let svg = build_placeholder_svg(raw_path);
    format!("data:image/svg+xml;utf8,{}", encode_uri_component(&svg))
}
