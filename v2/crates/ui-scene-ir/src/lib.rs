//! Framework-agnostic UI scene IR and canonical `DrawOp` lowering.

pub mod font_atlas;
pub mod style;

pub use font_atlas::{AtlasPage, FontAtlas, FontError, GlyphEntry, ATLAS_PAGE_SIZE};
pub use style::{
    is_allowed_style_key, is_forbidden_blur_key, StyleError, StylePatch, STYLE_PATCH_ALLOWLIST,
};

use contracts::common::RectU32;
use contracts::display::{ColorRgba, DrawOp, TextureKey, UiFrame, UvRect, ViewportSpec};

/// Framework-agnostic UI scene node tree lowered into canonical `DrawOp` streams.
#[derive(Clone, Debug, PartialEq)]
pub enum SceneNode {
    /// Logical grouping container with no direct draw op of its own.
    Group { children: Vec<SceneNode> },
    /// Solid rounded rectangle.
    Rect {
        dst: RectU32,
        color: ColorRgba,
        radius: f32,
    },
    /// Two-stop linear gradient quad.
    LinearGradient {
        dst: RectU32,
        start: ColorRgba,
        end: ColorRgba,
        angle_deg: f32,
    },
    /// Drop shadow quad.
    ShadowQuad {
        dst: RectU32,
        color: ColorRgba,
        spread: f32,
        radius: f32,
    },
    /// Textured quad referencing either an uploaded asset or glyph atlas page.
    TexturedQuad {
        key: TextureKey,
        src_uv: UvRect,
        dst: RectU32,
        tint: ColorRgba,
    },
    /// Text run lowered into per-glyph `DrawOp::TexturedQuad` via [`FontAtlas`].
    Text {
        text: String,
        x: u32,
        y: u32,
        font_size: f32,
        color: ColorRgba,
    },
    /// Clipping region wrapping child nodes in balanced `PushClip` / `PopClip`.
    Clip {
        rect: RectU32,
        children: Vec<SceneNode>,
    },
}

/// Lowers a `SceneNode` tree into a canonical `contracts::display::UiFrame`.
///
/// Any `SceneNode::Text` nodes encountered without a [`FontAtlas`] are skipped
/// rather than emitting solid-rectangle placeholders.
pub fn lower_to_frame(root: &SceneNode, frame_id: u64, viewport: ViewportSpec) -> UiFrame {
    let mut ops = Vec::new();
    let _ = lower_node(root, None, false, &mut ops);
    UiFrame {
        frame_id,
        surface_epoch: viewport.surface_epoch,
        viewport: RectU32 {
            x: 0,
            y: 0,
            width: viewport.width,
            height: viewport.height,
        },
        dirty_rects: Vec::new(),
        ops,
    }
}

/// Lowers a `SceneNode` tree into a canonical `UiFrame`, rasterizing
/// `SceneNode::Text` nodes into per-glyph `DrawOp::TexturedQuad` ops via `atlas`.
pub fn lower_to_frame_with_atlas(
    root: &SceneNode,
    frame_id: u64,
    viewport: ViewportSpec,
    atlas: &mut FontAtlas,
) -> UiFrame {
    let mut ops = Vec::new();
    let _ = lower_node(root, Some(atlas), false, &mut ops);
    UiFrame {
        frame_id,
        surface_epoch: viewport.surface_epoch,
        viewport: RectU32 {
            x: 0,
            y: 0,
            width: viewport.width,
            height: viewport.height,
        },
        dirty_rects: Vec::new(),
        ops,
    }
}

/// Lowers a `SceneNode` tree into a canonical `UiFrame`, rasterizing
/// `SceneNode::Text` nodes into per-glyph `DrawOp::TexturedQuad` ops via `atlas`
/// and returning `Err(FontError)` if any glyph fails to rasterize.
pub fn lower_to_frame_with_atlas_checked(
    root: &SceneNode,
    frame_id: u64,
    viewport: ViewportSpec,
    atlas: &mut FontAtlas,
) -> Result<UiFrame, FontError> {
    let mut ops = Vec::new();
    lower_node(root, Some(atlas), true, &mut ops)?;
    Ok(UiFrame {
        frame_id,
        surface_epoch: viewport.surface_epoch,
        viewport: RectU32 {
            x: 0,
            y: 0,
            width: viewport.width,
            height: viewport.height,
        },
        dirty_rects: Vec::new(),
        ops,
    })
}

fn lower_node(
    node: &SceneNode,
    mut atlas: Option<&mut FontAtlas>,
    strict_fonts: bool,
    ops: &mut Vec<DrawOp>,
) -> Result<(), FontError> {
    match node {
        SceneNode::Group { children } => {
            for child in children {
                lower_node(child, atlas.as_deref_mut(), strict_fonts, ops)?;
            }
        }
        SceneNode::Rect { dst, color, radius } => {
            ops.push(DrawOp::Rect {
                dst: *dst,
                color: *color,
                radius: *radius,
            });
        }
        SceneNode::LinearGradient {
            dst,
            start,
            end,
            angle_deg,
        } => {
            ops.push(DrawOp::LinearGradient {
                dst: *dst,
                start: *start,
                end: *end,
                angle_deg: *angle_deg,
            });
        }
        SceneNode::ShadowQuad {
            dst,
            color,
            spread,
            radius,
        } => {
            ops.push(DrawOp::ShadowQuad {
                dst: *dst,
                color: *color,
                spread: *spread,
                radius: *radius,
            });
        }
        SceneNode::TexturedQuad {
            key,
            src_uv,
            dst,
            tint,
        } => {
            ops.push(DrawOp::TexturedQuad {
                key: key.clone(),
                src_uv: *src_uv,
                dst: *dst,
                tint: *tint,
            });
        }
        SceneNode::Text {
            text,
            x,
            y,
            font_size,
            color,
        } => {
            if let Some(atlas) = atlas.as_deref_mut() {
                if strict_fonts {
                    atlas.layout_text_ops_checked(text, *x, *y, *font_size, *color, ops)?;
                } else {
                    atlas.layout_text_ops(text, *x, *y, *font_size, *color, ops);
                }
            }
        }
        SceneNode::Clip { rect, children } => {
            ops.push(DrawOp::PushClip { rect: *rect });
            for child in children {
                lower_node(child, atlas.as_deref_mut(), strict_fonts, ops)?;
            }
            ops.push(DrawOp::PopClip);
        }
    }
    Ok(())
}
