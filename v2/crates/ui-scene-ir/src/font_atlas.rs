//! Shelf-packed `512x512` `Alpha8` glyph atlas rasterized via `fontdue`.
//! Pure core module: accepts raw TTF/OTF bytes only (zero filesystem I/O).

use std::collections::HashMap;
use std::fmt;

use contracts::common::RectU32;
use contracts::display::{ColorRgba, DrawOp, TextureKey, UvRect};
use fontdue::{Font, FontSettings};

/// Edge length (in pixels) of every square `Alpha8` glyph atlas page.
pub const ATLAS_PAGE_SIZE: u32 = 512;
const GLYPH_PADDING: u32 = 1;

/// Single rasterized glyph placement within an [`AtlasPage`].
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct GlyphEntry {
    pub page: u32,
    pub uv: UvRect,
    pub width: u32,
    pub height: u32,
    pub bearing_x: i32,
    pub bearing_y: i32,
    pub advance: f32,
}

/// Square `512x512` `Alpha8` atlas page holding rasterized glyph coverage bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AtlasPage {
    pub index: u32,
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl AtlasPage {
    fn new(index: u32) -> Self {
        let len = (ATLAS_PAGE_SIZE * ATLAS_PAGE_SIZE) as usize;
        Self { index, width: ATLAS_PAGE_SIZE, height: ATLAS_PAGE_SIZE, pixels: vec![0u8; len] }
    }

    fn blit_alpha8(&mut self, dst_x: u32, dst_y: u32, w: u32, h: u32, bitmap: &[u8]) {
        let stride = self.width as usize;
        for row in 0..h as usize {
            let src = row * w as usize;
            let dst = (dst_y as usize + row) * stride + dst_x as usize;
            self.pixels[dst..dst + w as usize].copy_from_slice(&bitmap[src..src + w as usize]);
        }
    }
}

/// Errors produced when loading a font or packing glyphs into atlas pages.
#[derive(Clone, Debug, PartialEq)]
pub enum FontError {
    InvalidFont(String),
    GlyphTooLarge { ch: char, px: f32, width: u32, height: u32 },
}

impl fmt::Display for FontError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidFont(msg) => write!(f, "invalid font bytes: {msg}"),
            Self::GlyphTooLarge { ch, px, width, height } => write!(
                f,
                "glyph {ch:?} at {px}px ({width}x{height}) exceeds {ATLAS_PAGE_SIZE}x{ATLAS_PAGE_SIZE} page"
            ),
        }
    }
}

impl std::error::Error for FontError {}

/// Pure-core shelf-packing `Alpha8` glyph atlas backed by `fontdue`.
pub struct FontAtlas {
    font: Font,
    pages: Vec<AtlasPage>,
    glyphs: HashMap<(char, u16), GlyphEntry>,
    cursor_x: u32,
    cursor_y: u32,
    shelf_height: u32,
}

impl fmt::Debug for FontAtlas {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FontAtlas")
            .field("page_count", &self.pages.len())
            .field("cached_glyphs", &self.glyphs.len())
            .finish()
    }
}

impl FontAtlas {
    /// Parses raw TTF/OTF font bytes without performing any filesystem I/O.
    pub fn from_ttf_bytes(bytes: &[u8]) -> Result<Self, FontError> {
        let font = Font::from_bytes(bytes, FontSettings::default())
            .map_err(|err| FontError::InvalidFont(err.to_string()))?;
        Ok(Self {
            font,
            pages: vec![AtlasPage::new(0)],
            glyphs: HashMap::new(),
            cursor_x: GLYPH_PADDING,
            cursor_y: GLYPH_PADDING,
            shelf_height: 0,
        })
    }

    pub fn has_char(&self, ch: char) -> bool {
        self.font.lookup_glyph_index(ch) != 0
    }

    pub fn pages(&self) -> &[AtlasPage] {
        &self.pages
    }

    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// Returns the cached or newly rasterized glyph placement for `(ch, px)`.
    pub fn rasterize_glyph(&mut self, ch: char, px: f32) -> Result<GlyphEntry, FontError> {
        let px_key = px.max(1.0).round() as u16;
        if let Some(&entry) = self.glyphs.get(&(ch, px_key)) {
            return Ok(entry);
        }

        let metrics = self.font.metrics(ch, px_key as f32);
        let (w, h) = (metrics.width as u32, metrics.height as u32);
        if w == 0 || h == 0 {
            let entry = GlyphEntry {
                page: 0,
                uv: UvRect { u0: 0.0, v0: 0.0, u1: 0.0, v1: 0.0 },
                width: 0,
                height: 0,
                bearing_x: metrics.xmin,
                bearing_y: metrics.ymin,
                advance: metrics.advance_width,
            };
            self.glyphs.insert((ch, px_key), entry);
            return Ok(entry);
        }

        let max_drawable = ATLAS_PAGE_SIZE - 2 * GLYPH_PADDING;
        if w > max_drawable || h > max_drawable {
            return Err(FontError::GlyphTooLarge { ch, px: px_key as f32, width: w, height: h });
        }

        let (metrics, bitmap) = self.font.rasterize(ch, px_key as f32);

        if self.cursor_x + w + GLYPH_PADDING > ATLAS_PAGE_SIZE {
            self.cursor_x = GLYPH_PADDING;
            self.cursor_y += self.shelf_height + GLYPH_PADDING;
            self.shelf_height = 0;
        }
        if self.cursor_y + h + GLYPH_PADDING > ATLAS_PAGE_SIZE {
            self.pages.push(AtlasPage::new(self.pages.len() as u32));
            self.cursor_x = GLYPH_PADDING;
            self.cursor_y = GLYPH_PADDING;
            self.shelf_height = 0;
        }

        let (dst_x, dst_y) = (self.cursor_x, self.cursor_y);
        let page_idx = (self.pages.len() - 1) as u32;
        self.pages[page_idx as usize].blit_alpha8(dst_x, dst_y, w, h, &bitmap);
        self.cursor_x += w + GLYPH_PADDING;
        self.shelf_height = self.shelf_height.max(h);

        let inv = 1.0 / ATLAS_PAGE_SIZE as f32;
        let entry = GlyphEntry {
            page: page_idx,
            uv: UvRect {
                u0: dst_x as f32 * inv,
                v0: dst_y as f32 * inv,
                u1: (dst_x + w) as f32 * inv,
                v1: (dst_y + h) as f32 * inv,
            },
            width: w,
            height: h,
            bearing_x: metrics.xmin,
            bearing_y: metrics.ymin,
            advance: metrics.advance_width,
        };
        self.glyphs.insert((ch, px_key), entry);
        Ok(entry)
    }

    /// Lowers `text` into per-glyph `DrawOp::TexturedQuad` ops (zero rect placeholders),
    /// returning `Err(FontError)` if any glyph fails to rasterize into an atlas page.
    pub fn layout_text_ops_checked(
        &mut self,
        text: &str,
        x: u32,
        y: u32,
        px: f32,
        color: ColorRgba,
        ops: &mut Vec<DrawOp>,
    ) -> Result<(), FontError> {
        let baseline_y = y as f32 + px;
        let mut cursor_x = x as f32;
        for ch in text.chars() {
            let entry = self.rasterize_glyph(ch, px)?;
            if !ch.is_whitespace() && entry.width > 0 && entry.height > 0 {
                push_glyph_quad(entry, cursor_x, baseline_y, color, ops);
            }
            cursor_x += entry.advance;
        }
        Ok(())
    }

    /// Lowers `text` into per-glyph `DrawOp::TexturedQuad` ops (zero rect placeholders).
    ///
    /// When a glyph fails to rasterize (e.g., exceeds [`ATLAS_PAGE_SIZE`]), its quad is
    /// omitted while `cursor_x` still advances by the glyph's horizontal advance so
    /// subsequent characters never collide or shift left.
    pub fn layout_text_ops(
        &mut self,
        text: &str,
        x: u32,
        y: u32,
        px: f32,
        color: ColorRgba,
        ops: &mut Vec<DrawOp>,
    ) {
        let px_key = px.max(1.0).round() as u16;
        let baseline_y = y as f32 + px;
        let mut cursor_x = x as f32;
        for ch in text.chars() {
            match self.rasterize_glyph(ch, px) {
                Ok(entry) => {
                    if !ch.is_whitespace() && entry.width > 0 && entry.height > 0 {
                        push_glyph_quad(entry, cursor_x, baseline_y, color, ops);
                    }
                    cursor_x += entry.advance;
                }
                Err(_) => {
                    cursor_x += self.font.metrics(ch, px_key as f32).advance_width;
                }
            }
        }
    }
}

fn push_glyph_quad(
    entry: GlyphEntry,
    cursor_x: f32,
    baseline_y: f32,
    color: ColorRgba,
    ops: &mut Vec<DrawOp>,
) {
    let gx = (cursor_x + entry.bearing_x as f32).round().max(0.0) as u32;
    let gy = (baseline_y - entry.height as f32 - entry.bearing_y as f32)
        .round()
        .max(0.0) as u32;
    ops.push(DrawOp::TexturedQuad {
        key: TextureKey::GlyphAtlas(entry.page),
        src_uv: entry.uv,
        dst: RectU32 { x: gx, y: gy, width: entry.width, height: entry.height },
        tint: color,
    });
}
