//! Deterministic TV screen host over `ui-scene-ir`.
//!
//! Builds canonical `SceneNode` trees and lowers them via
//! `ui_scene_ir::lower_to_frame` into `contracts::display::UiFrame` streams
//! using only the 6 canonical `DrawOp` variants.

use contracts::common::{AssetId, AssetVariant, RectU32};
use contracts::display::{ColorRgba, TextureKey, UiFrame, UvRect, ViewportSpec};
use ui_scene_ir::{lower_to_frame, SceneNode};

const FULL_UV: UvRect = UvRect { u0: 0.0, v0: 0.0, u1: 1.0, v1: 1.0 };

const fn rgba(r: u8, g: u8, b: u8, a: u8) -> ColorRgba {
    ColorRgba { r, g, b, a }
}

const BG_DARK: ColorRgba = rgba(12, 16, 24, 255);
const BG_ELEVATED: ColorRgba = rgba(22, 28, 40, 255);
const BG_RAIL: ColorRgba = rgba(16, 20, 30, 255);
const BG_CARD: ColorRgba = rgba(30, 38, 54, 255);
const ACCENT: ColorRgba = rgba(86, 156, 255, 255);
const SCRIM_CLEAR: ColorRgba = rgba(0, 0, 0, 0);
const SCRIM_DARK: ColorRgba = rgba(8, 10, 14, 210);
const SHADOW: ColorRgba = rgba(0, 0, 0, 120);
const WHITE: ColorRgba = rgba(255, 255, 255, 255);
const TEXT_MUTED: ColorRgba = rgba(190, 200, 216, 255);

/// Canonical TV screens hosted by [`TvScreenHost`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TvScreen {
    Home,
    Catalog,
    Search,
    Settings,
    Player,
}

/// Rust host building deterministic `ui-scene-ir` trees and canonical
/// `contracts::display::UiFrame`s for each TV screen.
pub struct TvScreenHost {
    viewport: ViewportSpec,
}

impl TvScreenHost {
    /// Creates a new TV screen host bound to `viewport`.
    pub fn new(viewport: ViewportSpec) -> Self {
        Self { viewport }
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
        let w = self.viewport.width;
        let h = self.viewport.height;
        match screen {
            TvScreen::Home => build_home_scene(w, h),
            TvScreen::Catalog => build_catalog_scene(w, h),
            TvScreen::Search => build_search_scene(w, h),
            TvScreen::Settings => build_settings_scene(w, h),
            TvScreen::Player => build_player_scene(w, h),
        }
    }

    /// Lowers the deterministic scene tree for `screen` into a canonical `UiFrame`.
    pub fn build_frame(&self, screen: TvScreen, frame_id: u64) -> UiFrame {
        let scene = self.build_scene(screen);
        lower_to_frame(&scene, frame_id, self.viewport)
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

fn asset_quad(id: &str, variant: AssetVariant, dst: RectU32) -> SceneNode {
    SceneNode::TexturedQuad {
        key: TextureKey::Asset { id: AssetId(id.to_string()), variant },
        src_uv: FULL_UV,
        dst,
        tint: WHITE,
    }
}

fn glyph_quad(atlas_page: u32, dst: RectU32, tint: ColorRgba) -> SceneNode {
    SceneNode::TexturedQuad {
        key: TextureKey::GlyphAtlas(atlas_page),
        src_uv: FULL_UV,
        dst,
        tint,
    }
}

fn build_home_scene(w: u32, h: u32) -> SceneNode {
    let pad_x = w / 24;
    let nav_h = (h / 12).max(1);
    let hero_y = nav_h + h / 32;
    let hero_w = w.saturating_sub(pad_x * 2);
    let hero_h = (h * 4 / 10).max(1);
    let shelf_y = hero_y + hero_h + h / 24;
    let shelf_h = h.saturating_sub(shelf_y + h / 24).max(1);
    let shelf_rect = clamped_rect(pad_x, shelf_y, hero_w, shelf_h, w, h);

    let card_gap = (w / 64).max(1);
    let card_count = 4u32;
    let card_w = (shelf_rect.width.saturating_sub(card_gap * (card_count - 1)) / card_count).max(1);
    let card_h = (shelf_rect.height * 4 / 5).max(1);

    let mut shelf_children = Vec::with_capacity(card_count as usize * 3);
    for idx in 0..card_count {
        let card = clamped_rect(shelf_rect.x + idx * (card_w + card_gap), shelf_rect.y, card_w, card_h, w, h);
        let label = clamped_rect(
            card.x + 8,
            card.y + card.height + 4,
            card.width.saturating_sub(16),
            shelf_rect.height.saturating_sub(card.height + 8),
            w,
            h,
        );
        shelf_children.push(shadow(card, 6.0, 10.0));
        shelf_children.push(asset_quad(&format!("home-shelf-{idx}"), AssetVariant::Poster, card));
        shelf_children.push(glyph_quad(0, label, TEXT_MUTED));
    }

    let hero = clamped_rect(pad_x, hero_y, hero_w, hero_h, w, h);
    SceneNode::Group {
        children: vec![
            gradient(rect(0, 0, w, h), BG_DARK, BG_ELEVATED),
            solid(rect(0, 0, w, nav_h), BG_RAIL, 0.0),
            glyph_quad(0, clamped_rect(pad_x, nav_h / 4, w / 6, nav_h / 2, w, h), WHITE),
            shadow(hero, 8.0, 12.0),
            asset_quad("home-hero", AssetVariant::Backdrop, hero),
            SceneNode::Clip { rect: shelf_rect, children: shelf_children },
        ],
    }
}

fn build_catalog_scene(w: u32, h: u32) -> SceneNode {
    let pad_x = w / 24;
    let bar_h = (h / 10).max(1);
    let grid_y = bar_h + h / 24;
    let grid_rect = clamped_rect(pad_x, grid_y, w.saturating_sub(pad_x * 2), h.saturating_sub(grid_y + h / 24), w, h);

    let (cols, rows) = (3u32, 2u32);
    let gap_x = (w / 48).max(1);
    let gap_y = (h / 36).max(1);
    let tile_w = (grid_rect.width.saturating_sub(gap_x * (cols - 1)) / cols).max(1);
    let tile_h = (grid_rect.height.saturating_sub(gap_y * (rows - 1)) / rows).max(1);

    let mut tiles = Vec::with_capacity((cols * rows) as usize * 3);
    for row in 0..rows {
        for col in 0..cols {
            let idx = row * cols + col;
            let tile = clamped_rect(
                grid_rect.x + col * (tile_w + gap_x),
                grid_rect.y + row * (tile_h + gap_y),
                tile_w,
                tile_h,
                w,
                h,
            );
            let img = clamped_rect(tile.x, tile.y, tile.width, (tile.height * 4 / 5).max(1), w, h);
            let label = clamped_rect(
                tile.x + 8,
                tile.y + img.height + 4,
                tile.width.saturating_sub(16),
                tile.height.saturating_sub(img.height + 8),
                w,
                h,
            );
            tiles.push(solid(tile, BG_CARD, 8.0));
            tiles.push(asset_quad(&format!("catalog-item-{idx}"), AssetVariant::Thumb, img));
            tiles.push(glyph_quad(0, label, WHITE));
        }
    }

    SceneNode::Group {
        children: vec![
            solid(rect(0, 0, w, h), BG_DARK, 0.0),
            solid(rect(0, 0, w, bar_h), BG_ELEVATED, 0.0),
            glyph_quad(0, clamped_rect(pad_x, bar_h / 4, w / 5, bar_h / 2, w, h), ACCENT),
            SceneNode::Clip { rect: grid_rect, children: tiles },
        ],
    }
}

fn build_search_scene(w: u32, h: u32) -> SceneNode {
    let pad_x = w / 24;
    let input_rect = clamped_rect(pad_x, h / 16, w.saturating_sub(pad_x * 2), (h / 11).max(1), w, h);
    let kbd_rect = clamped_rect(pad_x, input_rect.y + input_rect.height + h / 32, input_rect.width, (h / 8).max(1), w, h);
    let results_y = kbd_rect.y + kbd_rect.height + h / 24;
    let results_rect = clamped_rect(pad_x, results_y, input_rect.width, h.saturating_sub(results_y + h / 24), w, h);

    let mut children = vec![
        solid(rect(0, 0, w, h), BG_DARK, 0.0),
        solid(input_rect, BG_ELEVATED, 10.0),
        glyph_quad(
            0,
            clamped_rect(input_rect.x + 16, input_rect.y + input_rect.height / 4, input_rect.width / 2, input_rect.height / 2, w, h),
            WHITE,
        ),
    ];

    let key_count = 6u32;
    let key_gap = (w / 96).max(1);
    let key_w = (kbd_rect.width.saturating_sub(key_gap * (key_count - 1)) / key_count).max(1);
    for idx in 0..key_count {
        children.push(solid(clamped_rect(kbd_rect.x + idx * (key_w + key_gap), kbd_rect.y, key_w, kbd_rect.height, w, h), BG_CARD, 6.0));
    }

    let mut results = Vec::new();
    let res_count = 3u32;
    let res_gap = (h / 48).max(1);
    let res_h = (results_rect.height.saturating_sub(res_gap * (res_count - 1)) / res_count).max(1);
    for idx in 0..res_count {
        let row = clamped_rect(results_rect.x, results_rect.y + idx * (res_h + res_gap), results_rect.width, res_h, w, h);
        results.push(solid(row, BG_ELEVATED, 8.0));
        results.push(asset_quad(
            &format!("search-hit-{idx}"),
            AssetVariant::Thumb,
            clamped_rect(row.x + 8, row.y + 6, row.height, row.height.saturating_sub(12), w, h),
        ));
        results.push(glyph_quad(
            0,
            clamped_rect(row.x + row.height + 20, row.y + row.height / 4, row.width / 2, row.height / 2, w, h),
            WHITE,
        ));
    }

    children.push(SceneNode::Clip { rect: results_rect, children: results });
    SceneNode::Group { children }
}

fn build_settings_scene(w: u32, h: u32) -> SceneNode {
    if w < 2 {
        return SceneNode::Group { children: Vec::new() };
    }
    // Exactly two top-level non-overlapping Clip panes: left rail + right detail.
    let rail_w = (w / 3).max(1).min(w.saturating_sub(1));
    let detail_w = w.saturating_sub(rail_w).max(1);
    let rail_rect = rect(0, 0, rail_w, h);
    let detail_rect = rect(rail_w, 0, detail_w, h);

    let rail_pad = (rail_w / 12).max(1);
    let rail_row_h = (h / 10).max(1);
    let mut rail_children = vec![solid(rail_rect, BG_RAIL, 0.0)];
    for idx in 0..5u32 {
        let ry = rail_pad + idx * (rail_row_h + h / 48);
        if ry >= h {
            break;
        }
        let row = clamped_rect(rail_pad, ry, rail_w.saturating_sub(rail_pad * 2), rail_row_h, rail_w, h);
        rail_children.push(solid(row, if idx == 0 { ACCENT } else { BG_CARD }, 8.0));
        rail_children.push(glyph_quad(0, clamped_rect(row.x + 12, row.y + row.height / 4, row.width.saturating_sub(24), row.height / 2, rail_w, h), WHITE));
    }

    let detail_pad = (detail_w / 16).max(1);
    let header_h = (h / 6).max(1);
    let mut detail_children = vec![
        solid(detail_rect, BG_DARK, 0.0),
        gradient(rect(detail_rect.x, 0, detail_rect.width, header_h), BG_ELEVATED, BG_DARK),
        glyph_quad(0, clamped_rect(detail_rect.x + detail_pad, header_h / 3, detail_rect.width / 2, header_h / 3, w, h), WHITE),
    ];
    let row_h = (h / 9).max(1);
    for idx in 0..4u32 {
        let ry = header_h + detail_pad + idx * (row_h + h / 40);
        if ry >= h {
            break;
        }
        let row = clamped_rect(detail_rect.x + detail_pad, ry, detail_rect.width.saturating_sub(detail_pad * 2), row_h, w, h);
        detail_children.push(solid(row, BG_ELEVATED, 8.0));
        detail_children.push(glyph_quad(0, clamped_rect(row.x + 16, row.y + row.height / 4, row.width / 2, row.height / 2, w, h), TEXT_MUTED));
    }

    SceneNode::Group {
        children: vec![
            SceneNode::Clip { rect: rail_rect, children: rail_children },
            SceneNode::Clip { rect: detail_rect, children: detail_children },
        ],
    }
}

fn build_player_scene(w: u32, h: u32) -> SceneNode {
    // Bottom transport overlay only. No top-right corner clock glyph is emitted.
    let scrim_h = (h / 4).max(1);
    let scrim = clamped_rect(0, h.saturating_sub(scrim_h), w, scrim_h, w, h);
    let pad_x = w / 20;
    let bar_w = w.saturating_sub(pad_x * 2).max(1);
    let track_h = (h / 90).max(2);
    let track_y = scrim.y + scrim.height / 2;
    let track = clamped_rect(pad_x, track_y, bar_w, track_h, w, h);
    let fill = clamped_rect(pad_x, track_y, (bar_w / 3).max(1), track_h, w, h);
    let controls_y = (track.y + track.height + h / 40).min(h.saturating_sub(2));
    let controls_h = h.saturating_sub(controls_y + h / 32).max(1);
    let pill = clamped_rect(pad_x, controls_y, (w / 10).max(1), controls_h, w, h);
    let title = clamped_rect(pad_x, scrim.y + scrim.height / 6, (w / 3).max(1), (scrim.height / 5).max(1), w, h);

    SceneNode::Group {
        children: vec![
            gradient(scrim, SCRIM_CLEAR, SCRIM_DARK),
            glyph_quad(0, title, WHITE),
            solid(track, BG_CARD, 4.0),
            solid(fill, ACCENT, 4.0),
            solid(pill, BG_ELEVATED, 8.0),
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
            TvScreen::Catalog,
            TvScreen::Search,
            TvScreen::Settings,
            TvScreen::Player,
        ];
        let viewports = [
            ViewportSpec { width: 0, height: 0, surface_epoch: 0 },
            ViewportSpec { width: 1920, height: 0, surface_epoch: 0 },
        ];
        for viewport in viewports {
            let host = TvScreenHost::new(viewport);
            for screen in screens {
                let frame = host.build_frame(screen, 1);
                assert!(
                    frame.ops.is_empty(),
                    "expected empty ops for {screen:?} at {viewport:?}, got {}",
                    frame.ops.len()
                );
            }
        }
    }

    #[test]
    fn settings_width_under_two_emits_empty_frame() {
        let host = TvScreenHost::new(ViewportSpec {
            width: 1,
            height: 10,
            surface_epoch: 0,
        });
        let frame = host.build_frame(TvScreen::Settings, 1);
        assert!(
            frame.ops.is_empty(),
            "expected empty ops for Settings at width=1, got {}",
            frame.ops.len()
        );
    }
}
