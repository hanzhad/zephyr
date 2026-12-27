//! Deterministic TV screen host over `ui-scene-ir`.
//!
//! Builds canonical `SceneNode` trees and lowers them via
//! `ui_scene_ir::lower_to_frame` / `lower_to_frame_with_atlas` into
//! `contracts::display::UiFrame` streams using only the 6 canonical `DrawOp` variants.

use std::collections::{HashMap, HashSet};

use bytes::Bytes;
use contracts::common::{AssetId, AssetVariant, RectU32};
use contracts::data::{AssetPixelReadPort, DecodedRgba};
use contracts::display::{
    ColorRgba, DisplaySurfacePort, SurfaceError, TextureFormat, TextureKey, UiFrame, UvRect,
    ViewportSpec,
};
use ui_scene_ir::{lower_to_frame, lower_to_frame_with_atlas, FontAtlas, SceneNode};

const FULL_UV: UvRect = UvRect { u0: 0.0, v0: 0.0, u1: 1.0, v1: 1.0 };
const MAX_RESET_RETRIES: usize = 3;

const fn rgba(r: u8, g: u8, b: u8, a: u8) -> ColorRgba {
    ColorRgba { r, g, b, a }
}

const BG_DARK: ColorRgba = rgba(11, 15, 23, 255); // #0B0F17
const BG_ELEVATED: ColorRgba = rgba(21, 28, 40, 255); // #151C28
const BG_RAIL: ColorRgba = rgba(15, 20, 30, 255);
const BG_CARD: ColorRgba = rgba(28, 35, 49, 255);
const PLACEHOLDER_DARK: ColorRgba = rgba(21, 28, 40, 255);
const ACCENT: ColorRgba = rgba(56, 189, 248, 255); // #38BDF8
const SCRIM_CLEAR: ColorRgba = rgba(0, 0, 0, 0);
const SCRIM_DARK: ColorRgba = rgba(11, 15, 23, 220);
const SHADOW: ColorRgba = rgba(0, 0, 0, 120);
const WHITE: ColorRgba = rgba(242, 245, 250, 255);
const TEXT_MUTED: ColorRgba = rgba(180, 189, 208, 255);

/// Canonical TV screens hosted by [`TvScreenHost`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TvScreen {
    Home,
    Channels,
    Movies,
    Detail,
    Settings,
    PlayerOsd,
    Catalog,
    Search,
    Player,
}

/// Card item rendered in a TV screen content grid.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TvCardItem {
    pub id: String,
    pub title: String,
    pub subtitle: String,
}

/// Dynamic content bound to [`TvScreenHost`] for live list-screen rendering.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TvScreenContent {
    pub section_title: String,
    pub items: Vec<TvCardItem>,
    pub focused_index: usize,
    pub volume: u8,
    pub muted: bool,
    pub playback_status: String,
    pub now_playing: Option<String>,
}

/// Rust host building deterministic `ui-scene-ir` trees and canonical
/// `contracts::display::UiFrame`s for each TV screen.
pub struct TvScreenHost {
    viewport: ViewportSpec,
    font_atlas: Option<FontAtlas>,
    content: TvScreenContent,
}

impl TvScreenHost {
    /// Creates a new TV screen host bound to `viewport`.
    pub fn new(viewport: ViewportSpec) -> Self {
        Self { viewport, font_atlas: None, content: TvScreenContent::default() }
    }

    /// Creates a new TV screen host with a `DejaVuSans` `Alpha8` [`FontAtlas`].
    pub fn with_font_atlas(viewport: ViewportSpec, atlas: FontAtlas) -> Self {
        Self { viewport, font_atlas: Some(atlas), content: TvScreenContent::default() }
    }

    /// Replaces the dynamic content rendered on list screens.
    pub fn set_content(&mut self, content: TvScreenContent) {
        self.content = content;
    }

    /// Returns the host viewport specification.
    pub fn viewport(&self) -> ViewportSpec {
        self.viewport
    }

    /// Builds the deterministic `ui-scene-ir` tree for `screen`.
    pub fn build_scene(&self, screen: TvScreen) -> SceneNode {
        if self.viewport.width == 0 || self.viewport.height == 0 {
            return SceneNode::Group { children: Vec::new() };
        }
        let (w, h) = (self.viewport.width, self.viewport.height);
        if !self.content.items.is_empty() {
            if let Some((title, prefix)) = match screen {
                TvScreen::Home => Some(("Home", "home")),
                TvScreen::Channels => Some(("Channels", "ch")),
                TvScreen::Movies => Some(("Movies", "movie")),
                TvScreen::Catalog => Some(("Catalog", "catalog")),
                _ => None,
            } {
                return build_content_scene(w, h, title, prefix, &self.content);
            }
        }
        match screen {
            TvScreen::Home => build_grid_scene(w, h, "Home", "home", 4, 1, 4),
            TvScreen::Channels => build_channels_scene(w, h),
            TvScreen::Movies => build_grid_scene(w, h, "Movies", "movie", 5, 2, 3),
            TvScreen::Detail => build_detail_scene(w, h),
            TvScreen::Settings => build_settings_scene(w, h),
            TvScreen::PlayerOsd | TvScreen::Player => build_player_osd_scene(w, h, screen == TvScreen::PlayerOsd),
            TvScreen::Catalog => build_grid_scene(w, h, "Catalog", "catalog", 4, 2, 4),
            TvScreen::Search => build_search_scene(w, h),
        }
    }

    /// Lowers the deterministic scene tree for `screen` into a canonical `UiFrame`.
    pub fn build_frame(&self, screen: TvScreen, frame_id: u64) -> UiFrame {
        let scene = self.build_scene(screen);
        lower_to_frame(&scene, frame_id, self.viewport)
    }

    /// Resolves non-blocking `Rgba8` posters, lowers `Alpha8` glyph quads via
    /// [`FontAtlas`], uploads textures, and submits the frame with `ContextReset` recovery.
    pub fn render_screen(
        &mut self,
        screen: TvScreen,
        frame_id: u64,
        pixels: &dyn AssetPixelReadPort,
        surface: &dyn DisplaySurfacePort,
    ) -> Result<UiFrame, SurfaceError> {
        let mut epoch = self.viewport.surface_epoch;
        for _ in 0..MAX_RESET_RETRIES {
            let scene = self.build_scene(screen);
            let mut seen = HashSet::new();
            let mut keys = Vec::new();
            collect_asset_keys(&scene, &mut seen, &mut keys);

            let mut available: HashMap<(AssetId, AssetVariant), DecodedRgba> = HashMap::new();
            for (id, variant) in keys {
                if let Ok(Some(decoded)) = pixels.read_decoded_rgba(&id, variant) {
                    available.insert((id, variant), decoded);
                }
            }
            let resolved = resolve_missing_assets(scene, &available);
            let vp = ViewportSpec { width: self.viewport.width, height: self.viewport.height, surface_epoch: epoch };
            let frame = match self.font_atlas.as_mut() {
                Some(atlas) => lower_to_frame_with_atlas(&resolved, frame_id, vp, atlas),
                None => lower_to_frame(&resolved, frame_id, vp),
            };

            if let Some(next_epoch) = upload_all_textures(surface, epoch, self.font_atlas.as_ref(), &available)? {
                epoch = next_epoch;
                self.viewport.surface_epoch = epoch;
                continue;
            }
            match surface.submit_ui_frame(frame.clone()) {
                Ok(()) => {
                    self.viewport.surface_epoch = epoch;
                    return Ok(frame);
                }
                Err(SurfaceError::ContextReset { new_epoch }) => {
                    epoch = new_epoch;
                    self.viewport.surface_epoch = epoch;
                }
                Err(err) => return Err(err),
            }
        }
        Err(SurfaceError::ContextReset { new_epoch: epoch })
    }
}

fn upload_all_textures(
    surface: &dyn DisplaySurfacePort,
    epoch: u64,
    atlas: Option<&FontAtlas>,
    assets: &HashMap<(AssetId, AssetVariant), DecodedRgba>,
) -> Result<Option<u64>, SurfaceError> {
    if let Some(atlas) = atlas {
        for page in atlas.pages() {
            match surface.upload_texture(
                epoch,
                TextureKey::GlyphAtlas(page.index),
                page.width,
                page.height,
                TextureFormat::Alpha8,
                Bytes::from(page.pixels.clone()),
            ) {
                Ok(()) => {}
                Err(SurfaceError::ContextReset { new_epoch }) => return Ok(Some(new_epoch)),
                Err(err) => return Err(err),
            }
        }
    }
    for ((id, variant), decoded) in assets {
        match surface.upload_texture(
            epoch,
            TextureKey::Asset { id: id.clone(), variant: *variant },
            decoded.width,
            decoded.height,
            TextureFormat::Rgba8,
            decoded.pixels.clone(),
        ) {
            Ok(()) => {}
            Err(SurfaceError::ContextReset { new_epoch }) => return Ok(Some(new_epoch)),
            Err(err) => return Err(err),
        }
    }
    Ok(None)
}

fn collect_asset_keys(
    node: &SceneNode,
    seen: &mut HashSet<(AssetId, AssetVariant)>,
    out: &mut Vec<(AssetId, AssetVariant)>,
) {
    match node {
        SceneNode::TexturedQuad { key: TextureKey::Asset { id, variant }, .. } => {
            let entry = (id.clone(), *variant);
            if seen.insert(entry.clone()) {
                out.push(entry);
            }
        }
        SceneNode::Group { children } | SceneNode::Clip { children, .. } => {
            for child in children {
                collect_asset_keys(child, seen, out);
            }
        }
        _ => {}
    }
}

fn resolve_missing_assets(
    node: SceneNode,
    available: &HashMap<(AssetId, AssetVariant), DecodedRgba>,
) -> SceneNode {
    match node {
        SceneNode::TexturedQuad { key: TextureKey::Asset { ref id, variant }, dst, .. } => {
            if available.contains_key(&(id.clone(), variant)) {
                node
            } else {
                SceneNode::Rect { dst, color: PLACEHOLDER_DARK, radius: 8.0 }
            }
        }
        SceneNode::Group { children } => SceneNode::Group {
            children: children.into_iter().map(|c| resolve_missing_assets(c, available)).collect(),
        },
        SceneNode::Clip { rect, children } => SceneNode::Clip {
            rect,
            children: children.into_iter().map(|c| resolve_missing_assets(c, available)).collect(),
        },
        other => other,
    }
}

fn rect(x: u32, y: u32, width: u32, height: u32) -> RectU32 {
    RectU32 { x, y, width: width.max(1), height: height.max(1) }
}

fn clamped_rect(x: u32, y: u32, width: u32, height: u32, max_w: u32, max_h: u32) -> RectU32 {
    let cx = x.min(max_w.saturating_sub(1));
    let cy = y.min(max_h.saturating_sub(1));
    let cw = width.max(1).min(max_w.saturating_sub(cx));
    let ch = height.max(1).min(max_h.saturating_sub(cy));
    rect(cx, cy, cw, ch)
}

fn solid(dst: RectU32, color: ColorRgba, radius: f32) -> SceneNode {
    SceneNode::Rect { dst, color, radius }
}

fn gradient(dst: RectU32, start: ColorRgba, end: ColorRgba) -> SceneNode {
    SceneNode::LinearGradient { dst, start, end, angle_deg: 180.0 }
}

fn shadow(dst: RectU32, spread: f32, radius: f32) -> SceneNode {
    SceneNode::ShadowQuad { dst, color: SHADOW, spread, radius }
}

fn text_node(text: &str, x: u32, y: u32, font_size: f32, color: ColorRgba) -> SceneNode {
    SceneNode::Text { text: text.to_string(), x, y, font_size, color }
}

fn asset_quad(id: &str, variant: AssetVariant, dst: RectU32) -> SceneNode {
    SceneNode::TexturedQuad {
        key: TextureKey::Asset { id: AssetId(id.to_string()), variant },
        src_uv: FULL_UV,
        dst,
        tint: WHITE,
    }
}

fn build_content_scene(w: u32, h: u32, active_label: &str, prefix: &str, content: &TvScreenContent) -> SceneNode {
    let rail_w = (w / 6).max(1).min(w.saturating_sub(2));
    let rail_pad = (rail_w / 10).max(1);
    let rail_row_h = (h / 12).max(1);
    let mut rail_children = vec![solid(rect(0, 0, rail_w, h), BG_RAIL, 0.0)];
    for (idx, label) in ["Home", "Channels", "Movies", "Search", "Settings"].iter().enumerate() {
        let ry = rail_pad + (idx as u32) * (rail_row_h + h / 48);
        if ry >= h {
            break;
        }
        let row = clamped_rect(rail_pad, ry, rail_w.saturating_sub(rail_pad * 2), rail_row_h, rail_w, h);
        let active = *label == active_label;
        rail_children.push(solid(row, if active { BG_ELEVATED } else { BG_RAIL }, 8.0));
        rail_children.push(text_node(label, row.x + 16, row.y + row.height / 2 + 6, 20.0, if active { WHITE } else { TEXT_MUTED }));
    }

    let pad_x = (w / 48).max(1);
    let pad_y = (h / 36).max(1);
    let main_x = (rail_w + pad_x).min(w.saturating_sub(2));
    let main_w = w.saturating_sub(main_x + pad_x).max(1);
    let hero_h = (h * 35 / 100).max(1);
    let hero = clamped_rect(main_x, pad_y, main_w, hero_h, w, h);
    let header = if content.section_title.is_empty() { active_label } else { &content.section_title };
    let focused = content.items.get(content.focused_index);
    let hero_key = focused
        .filter(|item| !item.id.is_empty())
        .map(|item| format!("{prefix}-hero-{}", item.id))
        .unwrap_or_else(|| format!("{prefix}-hero"));
    let mut children = vec![
        gradient(rect(0, 0, w, h), BG_DARK, BG_ELEVATED),
        SceneNode::Clip { rect: rect(0, 0, rail_w, h), children: rail_children },
        shadow(hero, 8.0, 12.0),
        asset_quad(&hero_key, AssetVariant::Backdrop, hero),
        gradient(hero, SCRIM_CLEAR, SCRIM_DARK),
        text_node(header, hero.x + 28, hero.y + 44, 24.0, TEXT_MUTED),
    ];
    if let Some(item) = focused {
        children.push(text_node(&item.title, hero.x + 28, hero.y + hero.height / 2, 36.0, WHITE));
        children.push(text_node(&item.subtitle, hero.x + 28, hero.y + hero.height / 2 + 40, 22.0, TEXT_MUTED));
    }
    let vol_label = if content.muted {
        "Muted".to_string()
    } else {
        format!("Vol {}%", content.volume)
    };
    let mut status_parts = Vec::new();
    if let Some(title) = content.now_playing.as_deref().filter(|t| !t.is_empty()) {
        status_parts.push(title.to_string());
    }
    if !content.playback_status.is_empty() {
        status_parts.push(content.playback_status.clone());
    }
    status_parts.push(vol_label);
    let status_line = status_parts.join(" \u{2022} ");
    children.push(text_node(&status_line, hero.x + 28, hero.y + hero.height.saturating_sub(24), 18.0, TEXT_MUTED));

    let shelf_y = (hero.y + hero.height + pad_y).min(h.saturating_sub(2));
    let shelf_h = h.saturating_sub(shelf_y + pad_y).max(1);
    let shelf_rect = clamped_rect(main_x, shelf_y, main_w, shelf_h, w, h);
    let gap = (w / 64).max(1);
    let page_size = 8usize;
    let safe_focus = content.focused_index.min(content.items.len().saturating_sub(1));
    let page_start = (safe_focus / page_size) * page_size;
    let page_items = &content.items[page_start..(page_start + page_size).min(content.items.len())];
    let cols = page_items.len().clamp(1, 4) as u32;
    let rows: u32 = if page_items.len() > 4 { 2 } else { 1 };
    let cw = (shelf_rect.width.saturating_sub(gap * (cols - 1)) / cols).max(1);
    let ch = (shelf_rect.height.saturating_sub(gap * rows.saturating_sub(1)) / rows).max(1);
    let b = 4u32;
    let mut shelf = Vec::new();
    for (local_idx, item) in page_items.iter().enumerate() {
        let abs_idx = page_start + local_idx;
        let r = local_idx as u32 / cols;
        let c = local_idx as u32 % cols;
        let card = clamped_rect(shelf_rect.x + c * (cw + gap), shelf_rect.y + r * (ch + gap), cw, ch, w, h);
        let mut card_children = Vec::new();
        if abs_idx == content.focused_index {
            card_children.push(solid(clamped_rect(card.x, card.y, card.width, b, w, h), ACCENT, 0.0));
            card_children.push(solid(clamped_rect(card.x, card.y + card.height.saturating_sub(b), card.width, b, w, h), ACCENT, 0.0));
            card_children.push(solid(clamped_rect(card.x, card.y, b, card.height, w, h), ACCENT, 0.0));
            card_children.push(solid(clamped_rect(card.x + card.width.saturating_sub(b), card.y, b, card.height, w, h), ACCENT, 0.0));
        }
        let inner = clamped_rect(card.x + b, card.y + b, card.width.saturating_sub(b * 2), card.height.saturating_sub(b * 2), w, h);
        let poster_h = (inner.height * 65 / 100).max(1);
        let poster = clamped_rect(inner.x + 4, inner.y + 4, inner.width.saturating_sub(8), poster_h, w, h);
        card_children.push(solid(inner, BG_CARD, 8.0));
        let poster_key = if item.id.is_empty() { format!("{prefix}-{abs_idx}") } else { format!("{prefix}-{}", item.id) };
        card_children.push(asset_quad(&poster_key, AssetVariant::Poster, poster));
        card_children.push(text_node(&item.title, inner.x + 12, inner.y + inner.height.saturating_sub(34), 20.0, WHITE));
        card_children.push(text_node(&item.subtitle, inner.x + 12, inner.y + inner.height.saturating_sub(12), 16.0, TEXT_MUTED));
        shelf.push(SceneNode::Clip { rect: card, children: card_children });
    }
    children.push(SceneNode::Clip { rect: shelf_rect, children: shelf });
    SceneNode::Group { children }
}

fn build_grid_scene(w: u32, h: u32, title: &str, prefix: &str, cols: u32, rows: u32, hero_num: u32) -> SceneNode {
    let pad_x = w / 24;
    let nav_h = (h / 12).max(1);
    let hero_y = nav_h + h / 32;
    let hero_w = w.saturating_sub(pad_x * 2).max(1);
    let hero_h = (h * hero_num / 10).max(1);
    let shelf_y = (hero_y + hero_h + h / 24).min(h.saturating_sub(2));
    let shelf_h = h.saturating_sub(shelf_y + h / 24).max(1);
    let shelf_rect = clamped_rect(pad_x, shelf_y, hero_w, shelf_h, w, h);

    let gap = (w / 64).max(1);
    let cw = (shelf_rect.width.saturating_sub(gap * (cols - 1)) / cols).max(1);
    let ch = (shelf_rect.height.saturating_sub(gap * rows.saturating_sub(1)) / rows).max(1);
    let mut children = vec![
        gradient(rect(0, 0, w, h), BG_DARK, BG_ELEVATED),
        solid(clamped_rect(0, 0, w, nav_h, w, h), BG_RAIL, 0.0),
        text_node(title, pad_x, nav_h / 2 + 8, 28.0, WHITE),
        shadow(clamped_rect(pad_x, hero_y, hero_w, hero_h, w, h), 8.0, 12.0),
        asset_quad(&format!("{prefix}-hero"), AssetVariant::Backdrop, clamped_rect(pad_x, hero_y, hero_w, hero_h, w, h)),
    ];
    let mut shelf = Vec::new();
    for r in 0..rows {
        for c in 0..cols {
            let cx = shelf_rect.x + c * (cw + gap);
            let cy = shelf_rect.y + r * (ch + gap);
            let card = clamped_rect(cx, cy, cw, ch, w, h);
            let poster = clamped_rect(card.x + 4, card.y + 4, card.width.saturating_sub(8), card.height * 3 / 4, w, h);
            shelf.push(solid(card, BG_CARD, 8.0));
            shelf.push(asset_quad(&format!("{prefix}-{r}-{c}"), AssetVariant::Poster, poster));
            shelf.push(text_node(&format!("{title} {c}"), card.x + 12, card.y + card.height.saturating_sub(14), 18.0, TEXT_MUTED));
        }
    }
    children.push(SceneNode::Clip { rect: shelf_rect, children: shelf });
    SceneNode::Group { children }
}

fn build_channels_scene(w: u32, h: u32) -> SceneNode {
    let pad_x = w / 24;
    let nav_h = (h / 12).max(1);
    let row_h = (h / 8).max(1);
    let mut children = vec![
        gradient(rect(0, 0, w, h), BG_DARK, BG_ELEVATED),
        solid(clamped_rect(0, 0, w, nav_h, w, h), BG_RAIL, 0.0),
        text_node("Channels", pad_x, nav_h / 2 + 8, 28.0, WHITE),
    ];
    let list_y = nav_h + h / 24;
    let list_rect = clamped_rect(pad_x, list_y, w.saturating_sub(pad_x * 2), h.saturating_sub(list_y + h / 24), w, h);
    let mut rows = Vec::new();
    for idx in 0..4u32 {
        let ry = list_rect.y + idx * (row_h + h / 36);
        if ry >= h {
            break;
        }
        let row = clamped_rect(list_rect.x, ry, list_rect.width, row_h, w, h);
        rows.push(solid(row, if idx == 0 { BG_ELEVATED } else { BG_CARD }, 10.0));
        rows.push(asset_quad(&format!("ch-{idx}"), AssetVariant::Logo, clamped_rect(row.x + 16, row.y + 12, row.height.saturating_sub(24), row.height.saturating_sub(24), w, h)));
        rows.push(text_node(&format!("Channel {}", idx + 1), row.x + row.height + 24, row.y + row.height / 2 + 6, 22.0, WHITE));
    }
    children.push(SceneNode::Clip { rect: list_rect, children: rows });
    SceneNode::Group { children }
}

fn build_detail_scene(w: u32, h: u32) -> SceneNode {
    let pad_x = w / 20;
    let poster_w = (w / 4).max(1);
    let poster_h = (h * 6 / 10).max(1);
    let poster = clamped_rect(pad_x, h / 6, poster_w, poster_h, w, h);
    let info_x = (poster.x + poster.width + w / 20).min(w.saturating_sub(2));
    let cta = clamped_rect(info_x, poster.y + poster.height / 2, (w / 6).max(1), (h / 14).max(1), w, h);
    SceneNode::Group {
        children: vec![
            gradient(rect(0, 0, w, h), BG_DARK, BG_ELEVATED),
            shadow(poster, 10.0, 12.0),
            asset_quad("detail-poster", AssetVariant::Poster, poster),
            text_node("Alpine Drift", info_x, poster.y + 42, 36.0, WHITE),
            text_node("Drama", info_x, poster.y + 84, 22.0, TEXT_MUTED),
            solid(cta, ACCENT, 10.0),
            text_node("Play", cta.x + 28, cta.y + cta.height / 2 + 8, 22.0, BG_DARK),
        ],
    }
}

fn build_search_scene(w: u32, h: u32) -> SceneNode {
    let pad_x = w / 20;
    let input = clamped_rect(pad_x, h / 12, w.saturating_sub(pad_x * 2), (h / 11).max(1), w, h);
    let results_y = input.y + input.height + h / 24;
    let results_rect = clamped_rect(pad_x, results_y, input.width, h.saturating_sub(results_y + h / 20), w, h);
    let row_h = (h / 9).max(1);
    let mut results = Vec::new();
    for idx in 0..4u32 {
        let ry = results_rect.y + idx * (row_h + h / 40);
        if ry >= h {
            break;
        }
        let row = clamped_rect(results_rect.x, ry, results_rect.width, row_h, w, h);
        results.push(solid(row, BG_CARD, 8.0));
        results.push(asset_quad(&format!("search-{idx}"), AssetVariant::Thumb, clamped_rect(row.x + 12, row.y + 8, row.height.saturating_sub(16), row.height.saturating_sub(16), w, h)));
        results.push(text_node(&format!("Result {}", idx + 1), row.x + row.height + 20, row.y + row.height / 2 + 6, 20.0, WHITE));
    }
    SceneNode::Group {
        children: vec![
            gradient(rect(0, 0, w, h), BG_DARK, BG_ELEVATED),
            solid(input, BG_ELEVATED, 12.0),
            text_node("Search", input.x + 24, input.y + input.height / 2 + 8, 24.0, TEXT_MUTED),
            SceneNode::Clip { rect: results_rect, children: results },
        ],
    }
}

fn build_settings_scene(w: u32, h: u32) -> SceneNode {
    if w < 2 {
        return SceneNode::Group { children: Vec::new() };
    }
    // Strictly two top-level non-overlapping Clip panes: left rail (~33%) + right detail (~67%).
    let rail_w = (w / 3).max(1).min(w.saturating_sub(1));
    let detail_w = w.saturating_sub(rail_w).max(1);
    let rail_rect = rect(0, 0, rail_w, h);
    let detail_rect = rect(rail_w, 0, detail_w, h);

    let rail_pad = (rail_w / 12).max(1);
    let rail_row_h = (h / 10).max(1);
    let mut rail_children = vec![solid(rail_rect, BG_RAIL, 0.0)];
    for (idx, label) in ["Display", "Audio", "Network", "Account", "About"].iter().enumerate() {
        let ry = rail_pad + (idx as u32) * (rail_row_h + h / 48);
        if ry >= h {
            break;
        }
        let row = clamped_rect(rail_pad, ry, rail_w.saturating_sub(rail_pad * 2), rail_row_h, rail_w, h);
        rail_children.push(solid(row, if idx == 0 { ACCENT } else { BG_CARD }, 8.0));
        rail_children.push(text_node(label, row.x + 16, row.y + row.height / 2 + 6, 20.0, if idx == 0 { BG_DARK } else { WHITE }));
    }

    let detail_pad = (detail_w / 16).max(1);
    let header_h = (h / 6).max(1);
    let mut detail_children = vec![
        solid(detail_rect, BG_DARK, 0.0),
        gradient(rect(detail_rect.x, 0, detail_rect.width, header_h), BG_ELEVATED, BG_DARK),
        text_node("Display Options", detail_rect.x + detail_pad, header_h / 2 + 8, 28.0, WHITE),
    ];
    let row_h = (h / 9).max(1);
    for (idx, label) in ["Resolution", "Overscan", "Color Space", "HDR"].iter().enumerate() {
        let ry = header_h + detail_pad + (idx as u32) * (row_h + h / 40);
        if ry >= h {
            break;
        }
        let row = clamped_rect(detail_rect.x + detail_pad, ry, detail_rect.width.saturating_sub(detail_pad * 2), row_h, w, h);
        detail_children.push(solid(row, BG_ELEVATED, 8.0));
        detail_children.push(text_node(label, row.x + 20, row.y + row.height / 2 + 6, 20.0, TEXT_MUTED));
    }

    SceneNode::Group {
        children: vec![
            SceneNode::Clip { rect: rail_rect, children: rail_children },
            SceneNode::Clip { rect: detail_rect, children: detail_children },
        ],
    }
}

fn build_player_osd_scene(w: u32, h: u32, osd_variant: bool) -> SceneNode {
    // Bottom transport overlay only. Zero top-right corner clock glyph is emitted.
    let scrim_h = (h / 4).max(1);
    let scrim = clamped_rect(0, h.saturating_sub(scrim_h), w, scrim_h, w, h);
    let pad_x = w / 20;
    let bar_w = w.saturating_sub(pad_x * 2).max(1);
    let track_h = (h / 90).max(2);
    let track_y = scrim.y + scrim.height / 2;
    let track = clamped_rect(pad_x, track_y, bar_w, track_h, w, h);
    let fill_div = if osd_variant { 2 } else { 3 };
    let fill = clamped_rect(pad_x, track_y, (bar_w / fill_div).max(1), track_h, w, h);
    let controls_y = (track.y + track.height + h / 40).min(h.saturating_sub(2));
    let controls_h = h.saturating_sub(controls_y + h / 32).max(1);
    let pill = clamped_rect(pad_x, controls_y, (w / 10).max(1), controls_h, w, h);
    let title = if osd_variant { "Now Playing" } else { "Player" };

    SceneNode::Group {
        children: vec![
            gradient(scrim, SCRIM_CLEAR, SCRIM_DARK),
            text_node(title, pad_x, scrim.y + scrim.height / 3, 28.0, WHITE),
            solid(track, BG_CARD, 4.0),
            solid(fill, ACCENT, 4.0),
            solid(pill, BG_ELEVATED, 8.0),
            text_node("Pause", pill.x + 20, pill.y + pill.height / 2 + 6, 18.0, WHITE),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_dimension_viewport_emits_empty_frame() {
        let screens = [
            TvScreen::Home,
            TvScreen::Channels,
            TvScreen::Movies,
            TvScreen::Detail,
            TvScreen::Settings,
            TvScreen::PlayerOsd,
            TvScreen::Catalog,
            TvScreen::Search,
            TvScreen::Player,
        ];
        for viewport in [
            ViewportSpec { width: 0, height: 0, surface_epoch: 0 },
            ViewportSpec { width: 1920, height: 0, surface_epoch: 0 },
        ] {
            let host = TvScreenHost::new(viewport);
            for screen in screens {
                assert!(host.build_frame(screen, 1).ops.is_empty());
            }
        }
    }

    #[test]
    fn settings_width_under_two_emits_empty_frame() {
        let host = TvScreenHost::new(ViewportSpec { width: 1, height: 10, surface_epoch: 0 });
        assert!(host.build_frame(TvScreen::Settings, 1).ops.is_empty());
    }
}
