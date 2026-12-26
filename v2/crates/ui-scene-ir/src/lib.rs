//! Framework-agnostic UI scene IR and canonical `DrawOp` lowering.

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
    /// Clipping region wrapping child nodes in balanced `PushClip` / `PopClip`.
    Clip {
        rect: RectU32,
        children: Vec<SceneNode>,
    },
}

/// Lowers a `SceneNode` tree into a canonical `contracts::display::UiFrame`.
pub fn lower_to_frame(root: &SceneNode, frame_id: u64, viewport: ViewportSpec) -> UiFrame {
    let mut ops = Vec::new();
    lower_node(root, &mut ops);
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

fn lower_node(node: &SceneNode, ops: &mut Vec<DrawOp>) {
    match node {
        SceneNode::Group { children } => {
            for child in children {
                lower_node(child, ops);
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
        SceneNode::Clip { rect, children } => {
            ops.push(DrawOp::PushClip { rect: *rect });
            for child in children {
                lower_node(child, ops);
            }
            ops.push(DrawOp::PopClip);
        }
    }
}
