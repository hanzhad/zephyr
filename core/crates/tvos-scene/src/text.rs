use std::path::Path;
use std::sync::Arc;

use fontdue::{Font, FontSettings};

pub const DEFAULT_FONT_PATH: &str = "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf";
pub const DEFAULT_BOLD_FONT_PATH: &str = "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf";

/// Text measurement and wrapping engine backed by `fontdue` with Cyrillic (`ru`/`uk`) and `U+2026` support.
#[derive(Clone)]
pub struct TextMeasurer {
    regular: Option<Arc<Font>>,
    bold: Option<Arc<Font>>,
    regular_bytes: Option<Arc<Vec<u8>>>,
    bold_bytes: Option<Arc<Vec<u8>>>,
}

impl std::fmt::Debug for TextMeasurer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextMeasurer")
            .field("has_regular_font", &self.regular.is_some())
            .field("has_bold_font", &self.bold.is_some())
            .finish()
    }
}

impl Default for TextMeasurer {
    fn default() -> Self {
        Self::from_default_system_fonts()
    }
}

impl TextMeasurer {
    /// Loads `/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf` (and Bold if present),
    /// falling back safely to deterministic glyph metrics if the font files are unavailable.
    pub fn from_default_system_fonts() -> Self {
        Self::from_paths(Path::new(DEFAULT_FONT_PATH), Some(Path::new(DEFAULT_BOLD_FONT_PATH)))
    }

    /// Loads TrueType fonts from disk, falling back gracefully on I/O or parse failure.
    pub fn from_paths(regular_path: &Path, bold_path: Option<&Path>) -> Self {
        let regular_bytes = std::fs::read(regular_path).ok().map(Arc::new);
        let regular = regular_bytes
            .as_ref()
            .and_then(|bytes| Font::from_bytes(bytes.as_slice(), FontSettings::default()).ok())
            .map(Arc::new);

        let bold_bytes = bold_path
            .and_then(|p| std::fs::read(p).ok())
            .map(Arc::new);
        let bold = bold_bytes
            .as_ref()
            .and_then(|bytes| Font::from_bytes(bytes.as_slice(), FontSettings::default()).ok())
            .map(Arc::new);

        if regular.is_none() {
            tracing::warn!(
                path = %regular_path.display(),
                "DejaVuSans.ttf not found; using fallback proportional text metrics"
            );
        }

        Self {
            regular,
            bold,
            regular_bytes,
            bold_bytes,
        }
    }

    /// Constructs a `TextMeasurer` from in-memory TrueType bytes.
    pub fn from_bytes(regular_bytes: Vec<u8>, bold_bytes: Option<Vec<u8>>) -> Self {
        let regular_arc = Arc::new(regular_bytes);
        let regular = Font::from_bytes(regular_arc.as_slice(), FontSettings::default())
            .ok()
            .map(Arc::new);
        let bold_arc = bold_bytes.map(Arc::new);
        let bold = bold_arc
            .as_ref()
            .and_then(|b| Font::from_bytes(b.as_slice(), FontSettings::default()).ok())
            .map(Arc::new);

        Self {
            regular_bytes: if regular.is_some() { Some(regular_arc) } else { None },
            regular,
            bold_bytes: if bold.is_some() { bold_arc } else { None },
            bold,
        }
    }

    /// Creates a metrics-only fallback measurer with no TrueType font loaded.
    pub fn fallback_only() -> Self {
        Self {
            regular: None,
            bold: None,
            regular_bytes: None,
            bold_bytes: None,
        }
    }

    pub fn regular_font_bytes(&self) -> Option<&[u8]> {
        self.regular_bytes.as_deref().map(Vec::as_slice)
    }

    pub fn bold_font_bytes(&self) -> Option<&[u8]> {
        self.bold_bytes.as_deref().map(Vec::as_slice)
    }

    pub fn has_loaded_font(&self) -> bool {
        self.regular.is_some()
    }

    /// Measures single-line advance width in pixels at `font_size` and `font_weight`.
    pub fn measure_width(&self, text: &str, font_size: f32, font_weight: u16) -> f32 {
        if text.is_empty() || font_size <= 0.0 {
            return 0.0;
        }
        let font = if font_weight >= 600 {
            self.bold.as_deref().or(self.regular.as_deref())
        } else {
            self.regular.as_deref()
        };

        if let Some(font) = font {
            let mut width = 0.0_f32;
            let mut prev: Option<char> = None;
            for ch in text.chars() {
                if let Some(p) = prev
                    && let Some(kern) = font.horizontal_kern(p, ch, font_size)
                {
                    width += kern;
                }
                let metrics = font.metrics(ch, font_size);
                width += metrics.advance_width;
                prev = Some(ch);
            }
            return width;
        }

        fallback_measure_text_width(text, font_size, font_weight)
    }
}

pub fn compute_line_height(font_size: f32) -> f32 {
    (font_size * 1.3).ceil()
}

/// Proportional fallback metric matching `@tvos/reconciler` `defaultMeasureTextWidth`.
pub fn fallback_measure_text_width(text: &str, font_size: f32, font_weight: u16) -> f32 {
    if text.is_empty() || font_size <= 0.0 {
        return 0.0;
    }
    let weight_scale = if font_weight >= 700 {
        1.06_f32
    } else if font_weight >= 600 {
        1.03_f32
    } else {
        1.0_f32
    };

    let mut units = 0.0_f32;
    for ch in text.chars() {
        if ch == ' ' || ch == '\t' {
            units += 0.28;
        } else if "ijlI.,:;'!|".contains(ch) {
            units += 0.30;
        } else if "mwMWЖШЩЮФ@".contains(ch) {
            units += 0.78;
        } else if ch.is_ascii_uppercase() {
            units += 0.62;
        } else if ('А'..='Я').contains(&ch) {
            units += 0.64;
        } else {
            units += 0.55;
        }
    }
    units * font_size * weight_scale
}

fn split_tokens(paragraph: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    let bytes = paragraph.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    while i < len {
        let start = i;
        if bytes[i].is_ascii_whitespace() {
            while i < len && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
        } else {
            while i < len && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            while i < len && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
        }
        tokens.push(&paragraph[start..i]);
    }
    if tokens.is_empty() {
        tokens.push(paragraph);
    }
    tokens
}

fn ellipsize_line(
    line: &str,
    max_width: f32,
    font_size: f32,
    font_weight: u16,
    measurer: &TextMeasurer,
) -> String {
    const ELLIPSIS: char = '\u{2026}';
    if !max_width.is_finite() || max_width <= 0.0 {
        return ELLIPSIS.to_string();
    }

    let mut candidate: Vec<char> = line.trim_end().chars().collect();
    loop {
        let mut test: String = candidate.iter().collect();
        test.push(ELLIPSIS);
        if candidate.is_empty() || measurer.measure_width(&test, font_size, font_weight) <= max_width {
            return test;
        }
        candidate.pop();
        while candidate.last().is_some_and(|c| c.is_whitespace()) {
            candidate.pop();
        }
    }
}

/// Wraps `text` into lines constrained by `max_width` and truncates at `max_lines` with `U+2026`.
pub fn layout_text_lines(
    text: &str,
    max_width: f32,
    max_lines: u32,
    font_size: f32,
    font_weight: u16,
    measurer: &TextMeasurer,
) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }

    let normalized_limit = max_lines as usize;
    let normalized_text = text.replace("\r\n", "\n");
    let paragraphs: Vec<&str> = normalized_text.split('\n').collect();

    if !max_width.is_finite() || max_width <= 0.0 {
        if normalized_limit > 0 && paragraphs.len() > normalized_limit {
            let mut sliced: Vec<String> = paragraphs[..normalized_limit]
                .iter()
                .map(|s| (*s).to_owned())
                .collect();
            if let Some(last) = sliced.last_mut() {
                last.push('\u{2026}');
            }
            return sliced;
        }
        return paragraphs.into_iter().map(str::to_owned).collect();
    }

    let mut lines: Vec<String> = Vec::new();
    let mut truncated = false;

    for (p_idx, &paragraph) in paragraphs.iter().enumerate() {
        if paragraph.is_empty() {
            if normalized_limit > 0 && lines.len() >= normalized_limit {
                truncated = true;
                break;
            }
            lines.push(String::new());
            continue;
        }

        let tokens = split_tokens(paragraph);
        let mut current_line = String::new();

        for token in tokens {
            let trimmed_token = token.trim_end();
            let mut test_with_space = current_line.clone();
            test_with_space.push_str(token);
            let mut test_trimmed = current_line.clone();
            test_trimmed.push_str(trimmed_token);

            if current_line.is_empty()
                || measurer.measure_width(&test_trimmed, font_size, font_weight) <= max_width
            {
                if current_line.is_empty()
                    && measurer.measure_width(trimmed_token, font_size, font_weight) > max_width
                {
                    let mut chunk = String::new();
                    for ch in trimmed_token.chars() {
                        let mut next_chunk = chunk.clone();
                        next_chunk.push(ch);
                        if !chunk.is_empty()
                            && measurer.measure_width(&next_chunk, font_size, font_weight) > max_width
                        {
                            if normalized_limit > 0 && lines.len() + 1 >= normalized_limit {
                                lines.push(std::mem::take(&mut chunk));
                                truncated = true;
                                break;
                            }
                            lines.push(chunk);
                            chunk = ch.to_string();
                        } else {
                            chunk = next_chunk;
                        }
                    }
                    if truncated {
                        break;
                    }
                    current_line = chunk;
                    current_line.push_str(&token[trimmed_token.len()..]);
                } else if measurer.measure_width(&test_with_space, font_size, font_weight)
                    <= max_width
                {
                    current_line = test_with_space;
                } else {
                    current_line = test_trimmed;
                }
            } else {
                if normalized_limit > 0 && lines.len() + 1 >= normalized_limit {
                    lines.push(current_line.trim_end().to_owned());
                    truncated = true;
                    break;
                }
                lines.push(current_line.trim_end().to_owned());
                let fresh_token = token.trim_start();
                let fresh_trimmed = fresh_token.trim_end();
                if measurer.measure_width(fresh_trimmed, font_size, font_weight) > max_width {
                    let mut chunk = String::new();
                    for ch in fresh_trimmed.chars() {
                        let mut next_chunk = chunk.clone();
                        next_chunk.push(ch);
                        if !chunk.is_empty()
                            && measurer.measure_width(&next_chunk, font_size, font_weight) > max_width
                        {
                            if normalized_limit > 0 && lines.len() + 1 >= normalized_limit {
                                lines.push(std::mem::take(&mut chunk));
                                truncated = true;
                                break;
                            }
                            lines.push(chunk);
                            chunk = ch.to_string();
                        } else {
                            chunk = next_chunk;
                        }
                    }
                    if truncated {
                        current_line.clear();
                        break;
                    }
                    current_line = chunk;
                    current_line.push_str(&fresh_token[fresh_trimmed.len()..]);
                } else {
                    current_line = fresh_token.to_owned();
                }
            }
        }

        if truncated {
            break;
        }

        if !current_line.is_empty() || lines.is_empty() {
            if normalized_limit > 0 && lines.len() >= normalized_limit {
                truncated = true;
                break;
            }
            lines.push(current_line.trim_end().to_owned());
        }

        if normalized_limit > 0 && lines.len() >= normalized_limit && p_idx + 1 < paragraphs.len()
        {
            truncated = true;
            break;
        }
    }

    if truncated && normalized_limit > 0 && !lines.is_empty() {
        let last_idx = lines.len().min(normalized_limit) - 1;
        lines.truncate(last_idx + 1);
        let ellipsized = ellipsize_line(
            &lines[last_idx],
            max_width,
            font_size,
            font_weight,
            measurer,
        );
        lines[last_idx] = ellipsized;
    }

    lines
}
