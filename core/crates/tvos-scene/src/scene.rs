use std::collections::{BTreeMap, HashMap};

use taffy::{
    AlignItems, AvailableSpace, Dimension, Display, FlexDirection, JustifyContent, LayoutInput,
    LengthPercentage, LengthPercentageAuto, NodeId, Position, Rect, Size, Style, TaffyTree,
    compute_leaf_layout,
};
use tvos_protocol::{DimensionValue, TextStyle, ViewStyle};

use crate::error::SceneError;
use crate::style::{
    ALL_ANIMATED_PROPERTIES, AnimatedProperty, SceneOp, TransitionEntry, node_animated_value,
    static_animated_value,
};
use crate::text::{TextMeasurer, compute_line_height, layout_text_lines};

pub const TV_VIEWPORT_WIDTH: u32 = 1920;
pub const TV_VIEWPORT_HEIGHT: u32 = 1080;
pub const PREVIEW_WIDTH: u32 = 640;
pub const PREVIEW_HEIGHT: u32 = 360;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeType {
    Root,
    View,
    Text,
    Image,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LayoutBox {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub visible: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CursorOverlayState {
    pub x: f32,
    pub y: f32,
    pub visible: bool,
    pub pressed: bool,
}

#[derive(Debug, Clone)]
pub struct SceneNode {
    pub id: u64,
    pub node_type: NodeType,
    pub style: TextStyle,
    pub text: String,
    pub src: String,
    pub max_lines: u32,
    pub children: Vec<u64>,
    pub parent_id: Option<u64>,
    pub transitions: BTreeMap<AnimatedProperty, TransitionEntry>,
}

/// Caches computed Taffy layout boxes and skips relayout when `UPDATE_STYLE` modifies
/// only `NON_LAYOUT_STYLE_KEYS`.
#[derive(Debug, Clone)]
pub struct DirtyLayoutCache {
    dirty: bool,
    pass_count: u64,
    boxes: HashMap<u64, LayoutBox>,
}

impl Default for DirtyLayoutCache {
    fn default() -> Self {
        Self::new()
    }
}

impl DirtyLayoutCache {
    pub fn new() -> Self {
        Self {
            dirty: true,
            pass_count: 0,
            boxes: HashMap::new(),
        }
    }

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn pass_count(&self) -> u64 {
        self.pass_count
    }

    pub fn boxes(&self) -> &HashMap<u64, LayoutBox> {
        &self.boxes
    }
}

/// Retained 1080p UI SceneGraph backed by `taffy::TaffyTree` and `fontdue` text measurement.
pub struct SceneGraph {
    viewport_width: u32,
    viewport_height: u32,
    nodes: HashMap<u64, SceneNode>,
    layout_cache: DirtyLayoutCache,
    text_measurer: TextMeasurer,
    cursor_overlay: Option<CursorOverlayState>,
}

impl Default for SceneGraph {
    fn default() -> Self {
        Self::new(
            TV_VIEWPORT_WIDTH,
            TV_VIEWPORT_HEIGHT,
            TextMeasurer::from_default_system_fonts(),
        )
    }
}

impl SceneGraph {
    pub fn new(viewport_width: u32, viewport_height: u32, text_measurer: TextMeasurer) -> Self {
        let mut nodes = HashMap::new();
        let root_style = TextStyle {
            view: ViewStyle {
                display: Some("flex".to_owned()),
                flex_direction: Some("column".to_owned()),
                width: Some(DimensionValue::Px(viewport_width as f32)),
                height: Some(DimensionValue::Px(viewport_height as f32)),
                ..Default::default()
            },
            ..Default::default()
        };
        nodes.insert(
            0,
            SceneNode {
                id: 0,
                node_type: NodeType::Root,
                style: root_style,
                text: String::new(),
                src: String::new(),
                max_lines: 0,
                children: Vec::new(),
                parent_id: None,
                transitions: BTreeMap::new(),
            },
        );

        Self {
            viewport_width,
            viewport_height,
            nodes,
            layout_cache: DirtyLayoutCache::new(),
            text_measurer,
            cursor_overlay: None,
        }
    }

    pub fn viewport_width(&self) -> u32 {
        self.viewport_width
    }

    pub fn viewport_height(&self) -> u32 {
        self.viewport_height
    }

    pub fn text_measurer(&self) -> &TextMeasurer {
        &self.text_measurer
    }

    pub fn node(&self, id: u64) -> Option<&SceneNode> {
        self.nodes.get(&id)
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    pub fn layout_pass_count(&self) -> u64 {
        self.layout_cache.pass_count()
    }

    pub fn is_layout_dirty(&self) -> bool {
        self.layout_cache.is_dirty()
    }

    pub fn cursor_overlay(&self) -> Option<CursorOverlayState> {
        self.cursor_overlay
    }

    pub fn set_cursor_overlay(&mut self, cursor: Option<CursorOverlayState>) {
        self.cursor_overlay = cursor;
    }

    /// Updates the virtual pointer cursor from a `0x01` `TOUCH_DELTA` frame.
    pub fn apply_touch_delta(&mut self, frame: &tvos_protocol::TouchDeltaFrame) {
        let mut state = self.cursor_overlay.unwrap_or(CursorOverlayState {
            x: self.viewport_width as f32 / 2.0,
            y: self.viewport_height as f32 / 2.0,
            visible: true,
            pressed: false,
        });
        if !frame.scroll && !frame.right_click {
            state.x = (state.x + f32::from(frame.dx)).clamp(0.0, self.viewport_width as f32);
            state.y = (state.y + f32::from(frame.dy)).clamp(0.0, self.viewport_height as f32);
        }
        state.visible = true;
        if frame.phase_end {
            state.pressed = false;
        } else if frame.tap {
            state.pressed = true;
        }
        self.cursor_overlay = Some(state);
    }

    /// Applies a batch of `SceneOp` mutations at timestamp `now_ms`.
    pub fn apply_ops(&mut self, ops: Vec<SceneOp>, now_ms: i64) {
        if ops.is_empty() {
            return;
        }

        for op in ops {
            match op {
                SceneOp::CreateView { id, style } => {
                    if id == 0 {
                        continue;
                    }
                    self.destroy_node_internal(id);
                    self.nodes.insert(
                        id,
                        SceneNode {
                            id,
                            node_type: NodeType::View,
                            style: TextStyle {
                                view: style,
                                ..Default::default()
                            },
                            text: String::new(),
                            src: String::new(),
                            max_lines: 0,
                            children: Vec::new(),
                            parent_id: None,
                            transitions: BTreeMap::new(),
                        },
                    );
                    self.layout_cache.mark_dirty();
                }
                SceneOp::CreateText {
                    id,
                    text,
                    style,
                    max_lines,
                } => {
                    if id == 0 {
                        continue;
                    }
                    self.destroy_node_internal(id);
                    self.nodes.insert(
                        id,
                        SceneNode {
                            id,
                            node_type: NodeType::Text,
                            style,
                            text,
                            src: String::new(),
                            max_lines,
                            children: Vec::new(),
                            parent_id: None,
                            transitions: BTreeMap::new(),
                        },
                    );
                    self.layout_cache.mark_dirty();
                }
                SceneOp::CreateImage { id, src, style } => {
                    if id == 0 {
                        continue;
                    }
                    self.destroy_node_internal(id);
                    self.nodes.insert(
                        id,
                        SceneNode {
                            id,
                            node_type: NodeType::Image,
                            style: TextStyle {
                                view: style,
                                ..Default::default()
                            },
                            text: String::new(),
                            src,
                            max_lines: 0,
                            children: Vec::new(),
                            parent_id: None,
                            transitions: BTreeMap::new(),
                        },
                    );
                    self.layout_cache.mark_dirty();
                }
                SceneOp::UpdateStyle { id, patch } => {
                    if let Some(node) = self.nodes.get_mut(&id) {
                        let duration_ms = match &patch.transition_ms {
                            crate::style::PatchField::Set(ms) => *ms,
                            crate::style::PatchField::Reset => 0,
                            crate::style::PatchField::Unchanged => {
                                node.style.view.transition_ms.unwrap_or(0)
                            }
                        };

                        let touched = patch.touched_animated_properties();
                        let mut prev_values = [0.0_f32; 4];
                        for (idx, prop) in ALL_ANIMATED_PROPERTIES.iter().enumerate() {
                            if touched[idx] {
                                prev_values[idx] =
                                    node_animated_value(&node.style, &node.transitions, *prop, now_ms);
                            }
                        }

                        let affects_layout = patch.apply_to(&mut node.style);

                        for (idx, prop) in ALL_ANIMATED_PROPERTIES.iter().enumerate() {
                            if !touched[idx] {
                                continue;
                            }
                            let from_val = prev_values[idx];
                            let to_val = static_animated_value(&node.style, *prop);
                            if duration_ms > 0 && from_val.to_bits() != to_val.to_bits() {
                                node.transitions.insert(
                                    *prop,
                                    TransitionEntry {
                                        from: from_val,
                                        to: to_val,
                                        start_ms: now_ms,
                                        duration_ms,
                                    },
                                );
                            } else if duration_ms == 0 {
                                node.transitions.remove(prop);
                            }
                        }

                        if affects_layout {
                            self.layout_cache.mark_dirty();
                        }
                    }
                }
                SceneOp::UpdateText { id, text } => {
                    if let Some(node) = self.nodes.get_mut(&id)
                        && node.node_type == NodeType::Text
                    {
                        node.text = text;
                        self.layout_cache.mark_dirty();
                    }
                }
                SceneOp::UpdateImage { id, src } => {
                    if let Some(node) = self.nodes.get_mut(&id)
                        && node.node_type == NodeType::Image
                    {
                        node.src = src;
                    }
                }
                SceneOp::AppendChild {
                    parent_id,
                    child_id,
                } => {
                    if parent_id != child_id
                        && self.nodes.contains_key(&parent_id)
                        && self.nodes.contains_key(&child_id)
                    {
                        self.detach_child(child_id);
                        if let Some(parent) = self.nodes.get_mut(&parent_id) {
                            parent.children.push(child_id);
                        }
                        if let Some(child) = self.nodes.get_mut(&child_id) {
                            child.parent_id = Some(parent_id);
                        }
                        self.layout_cache.mark_dirty();
                    }
                }
                SceneOp::InsertBefore {
                    parent_id,
                    child_id,
                    before_id,
                } => {
                    if parent_id != child_id
                        && self.nodes.contains_key(&parent_id)
                        && self.nodes.contains_key(&child_id)
                    {
                        self.detach_child(child_id);
                        if let Some(parent) = self.nodes.get_mut(&parent_id) {
                            if let Some(idx) = parent.children.iter().position(|&c| c == before_id) {
                                parent.children.insert(idx, child_id);
                            } else {
                                parent.children.push(child_id);
                            }
                        }
                        if let Some(child) = self.nodes.get_mut(&child_id) {
                            child.parent_id = Some(parent_id);
                        }
                        self.layout_cache.mark_dirty();
                    }
                }
                SceneOp::RemoveChild {
                    parent_id,
                    child_id,
                } => {
                    if let Some(parent) = self.nodes.get_mut(&parent_id)
                        && let Some(idx) = parent.children.iter().position(|&c| c == child_id)
                    {
                        parent.children.remove(idx);
                    }
                    if let Some(child) = self.nodes.get_mut(&child_id)
                        && child.parent_id == Some(parent_id)
                    {
                        child.parent_id = None;
                    }
                    self.layout_cache.mark_dirty();
                }
                SceneOp::DestroyNode { id } => {
                    self.destroy_node_internal(id);
                }
            }
        }
    }

    fn destroy_node_internal(&mut self, id: u64) {
        if id == 0 || !self.nodes.contains_key(&id) {
            return;
        }
        self.detach_child(id);
        if let Some(removed) = self.nodes.remove(&id) {
            for child_id in removed.children {
                if let Some(child) = self.nodes.get_mut(&child_id)
                    && child.parent_id == Some(id)
                {
                    child.parent_id = None;
                }
            }
        }
        self.layout_cache.boxes.remove(&id);
        self.layout_cache.mark_dirty();
    }

    fn detach_child(&mut self, child_id: u64) {
        let old_parent_id = self.nodes.get(&child_id).and_then(|n| n.parent_id);
        if let Some(pid) = old_parent_id
            && let Some(parent) = self.nodes.get_mut(&pid)
            && let Some(idx) = parent.children.iter().position(|&c| c == child_id)
        {
            parent.children.remove(idx);
        }
        if let Some(child) = self.nodes.get_mut(&child_id) {
            child.parent_id = None;
        }
    }

    pub fn has_active_transitions(&self, now_ms: i64) -> bool {
        self.nodes.values().any(|node| {
            node.transitions
                .values()
                .any(|t| now_ms < t.start_ms.saturating_add(i64::from(t.duration_ms)))
        })
    }

    pub fn prune_completed_transitions(&mut self, now_ms: i64) {
        for node in self.nodes.values_mut() {
            node.transitions
                .retain(|_, t| now_ms < t.start_ms.saturating_add(i64::from(t.duration_ms)));
        }
    }

    /// Evaluates animated node property at `now_ms` without invoking QuickJS.
    pub fn animated_value(&self, node_id: u64, prop: AnimatedProperty, now_ms: i64) -> Option<f32> {
        self.nodes
            .get(&node_id)
            .map(|node| node_animated_value(&node.style, &node.transitions, prop, now_ms))
    }

    /// Computes or returns cached Flexbox layout boxes via `TaffyTree::compute_layout_with_measure`.
    pub fn ensure_layout(&mut self) -> Result<&HashMap<u64, LayoutBox>, SceneError> {
        if !self.layout_cache.is_dirty() {
            return Ok(self.layout_cache.boxes());
        }

        let mut taffy: TaffyTree<u64> = TaffyTree::new();
        let mut scene_to_taffy: HashMap<u64, NodeId> = HashMap::with_capacity(self.nodes.len());

        // Create Taffy nodes for all scene nodes
        for (&scene_id, node) in &self.nodes {
            let taffy_style = to_taffy_style(node);
            let taffy_id = taffy
                .new_leaf_with_context(taffy_style, scene_id)
                .map_err(|e| SceneError::Layout(e.to_string()))?;
            scene_to_taffy.insert(scene_id, taffy_id);
        }

        // Link parent/child relationships
        for (&scene_id, node) in &self.nodes {
            if node.children.is_empty() {
                continue;
            }
            let parent_taffy = scene_to_taffy[&scene_id];
            let child_taffy_ids: Vec<NodeId> = node
                .children
                .iter()
                .filter_map(|cid| scene_to_taffy.get(cid).copied())
                .collect();
            taffy
                .set_children(parent_taffy, &child_taffy_ids)
                .map_err(|e| SceneError::Layout(e.to_string()))?;
        }

        let root_taffy = scene_to_taffy[&0];
        let available = Size {
            width: AvailableSpace::Definite(self.viewport_width as f32),
            height: AvailableSpace::Definite(self.viewport_height as f32),
        };

        let nodes_ref = &self.nodes;
        let measurer_ref = &self.text_measurer;

        taffy
            .compute_layout_with_measure(
                root_taffy,
                available,
                |inputs: LayoutInput,
                 _node_id: NodeId,
                 context: Option<&mut u64>,
                 style: &Style| {
                    let Some(scene_id) = context.copied() else {
                        return compute_leaf_layout(inputs, style, |_, _| 0.0, |_, _| Size::ZERO);
                    };
                    let Some(node) = nodes_ref.get(&scene_id) else {
                        return compute_leaf_layout(inputs, style, |_, _| 0.0, |_, _| Size::ZERO);
                    };

                    if node.node_type != NodeType::Text {
                        return compute_leaf_layout(inputs, style, |_, _| 0.0, |_, _| Size::ZERO);
                    }

                    let (pad_h, _pad_v) = extract_padding(&node.style);
                    let font_size = node.style.font_size.unwrap_or(24.0);
                    let font_weight = node.style.font_weight.unwrap_or(400);
                    let max_lines = node.max_lines;
                    let text = node.text.as_str();
                    let line_height = compute_line_height(font_size);

                    compute_leaf_layout(
                        inputs,
                        style,
                        |_, _| 0.0,
                        |known, avail| {
                            let max_content_w = if let Some(kw) = known.width {
                                (kw - pad_h * 2.0).max(0.0)
                            } else {
                                match avail.width {
                                    AvailableSpace::Definite(w) => w.max(0.0),
                                    AvailableSpace::MinContent => 0.0,
                                    AvailableSpace::MaxContent => f32::INFINITY,
                                }
                            };

                            let lines = if known.width.is_none()
                                && matches!(avail.width, AvailableSpace::MaxContent)
                            {
                                let normalized = text.replace("\r\n", "\n");
                                let mut paragraphs: Vec<String> = if normalized.is_empty() {
                                    Vec::new()
                                } else {
                                    normalized.split('\n').map(str::to_owned).collect()
                                };
                                if max_lines > 0 && paragraphs.len() > max_lines as usize {
                                    paragraphs.truncate(max_lines as usize);
                                    if let Some(last) = paragraphs.last_mut() {
                                        last.push('\u{2026}');
                                    }
                                }
                                paragraphs
                            } else {
                                layout_text_lines(
                                    text,
                                    max_content_w,
                                    max_lines,
                                    font_size,
                                    font_weight,
                                    measurer_ref,
                                )
                            };

                            let mut measured_w = 0.0_f32;
                            for line in &lines {
                                measured_w = measured_w
                                    .max(measurer_ref.measure_width(line, font_size, font_weight));
                            }
                            let line_count = lines.len().max(usize::from(!text.is_empty()));
                            let content_w = if max_content_w.is_finite() {
                                measured_w.ceil().min(max_content_w)
                            } else {
                                measured_w.ceil()
                            };
                            let content_h = (line_count as f32) * line_height;
                            Size {
                                width: content_w,
                                height: content_h,
                            }
                        },
                    )
                },
            )
            .map_err(|e| SceneError::Layout(e.to_string()))?;

        let mut boxes = HashMap::with_capacity(self.nodes.len());
        self.collect_layout_boxes(0, 0.0, 0.0, true, &taffy, &scene_to_taffy, &mut boxes);

        self.layout_cache.boxes = boxes;
        self.layout_cache.dirty = false;
        self.layout_cache.pass_count += 1;

        Ok(self.layout_cache.boxes())
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_layout_boxes(
        &self,
        scene_id: u64,
        parent_abs_x: f32,
        parent_abs_y: f32,
        parent_visible: bool,
        taffy: &TaffyTree<u64>,
        scene_to_taffy: &HashMap<u64, NodeId>,
        boxes: &mut HashMap<u64, LayoutBox>,
    ) {
        let Some(node) = self.nodes.get(&scene_id) else {
            return;
        };
        let node_visible =
            parent_visible && node.style.view.display.as_deref() != Some("none");

        if !node_visible {
            boxes.insert(
                scene_id,
                LayoutBox {
                    x: 0.0,
                    y: 0.0,
                    width: 0.0,
                    height: 0.0,
                    visible: false,
                },
            );
            for &child_id in &node.children {
                self.collect_layout_boxes(
                    child_id,
                    0.0,
                    0.0,
                    false,
                    taffy,
                    scene_to_taffy,
                    boxes,
                );
            }
            return;
        }

        let (abs_x, abs_y, width, height) = if let Some(&taffy_id) = scene_to_taffy.get(&scene_id)
            && let Ok(layout) = taffy.layout(taffy_id)
        {
            (
                parent_abs_x + layout.location.x,
                parent_abs_y + layout.location.y,
                layout.size.width.max(0.0),
                layout.size.height.max(0.0),
            )
        } else {
            (parent_abs_x, parent_abs_y, 0.0, 0.0)
        };

        boxes.insert(
            scene_id,
            LayoutBox {
                x: abs_x,
                y: abs_y,
                width,
                height,
                visible: true,
            },
        );

        for &child_id in &node.children {
            self.collect_layout_boxes(
                child_id,
                abs_x,
                abs_y,
                true,
                taffy,
                scene_to_taffy,
                boxes,
            );
        }
    }

    pub fn layout_box(&self, id: u64) -> Option<LayoutBox> {
        self.layout_cache.boxes.get(&id).copied()
    }
}

pub(crate) fn extract_padding(style: &TextStyle) -> (f32, f32) {
    let base = style.view.padding.unwrap_or(0.0).max(0.0);
    let h = style.view.padding_horizontal.unwrap_or(base).max(0.0);
    let v = style.view.padding_vertical.unwrap_or(base).max(0.0);
    (h, v)
}

fn to_taffy_dimension(dim: Option<&DimensionValue>) -> Dimension {
    match dim {
        Some(DimensionValue::Px(v)) if v.is_finite() => Dimension::length((*v).max(0.0)),
        Some(DimensionValue::Percent(s)) => {
            if let Some(raw) = s.strip_suffix('%')
                && let Ok(pct) = raw.trim().parse::<f32>()
                && pct.is_finite()
            {
                return Dimension::percent((pct / 100.0).max(0.0));
            }
            Dimension::auto()
        }
        _ => Dimension::auto(),
    }
}

fn to_taffy_inset(val: Option<f32>) -> LengthPercentageAuto {
    match val {
        Some(v) if v.is_finite() => LengthPercentageAuto::length(v),
        _ => LengthPercentageAuto::auto(),
    }
}

fn to_taffy_style(node: &SceneNode) -> Style {
    let vs = &node.style.view;

    let display = match vs.display.as_deref() {
        Some("none") => Display::None,
        _ => Display::Flex,
    };

    let position = match vs.position.as_deref() {
        Some("absolute") => Position::Absolute,
        _ => Position::Relative,
    };

    let flex_direction = match vs.flex_direction.as_deref() {
        Some("row") => FlexDirection::Row,
        _ => FlexDirection::Column,
    };

    let justify_content = match vs.justify_content.as_deref() {
        Some("center") => JustifyContent::CENTER,
        Some("flex-end") => JustifyContent::FLEX_END,
        Some("space-between") => JustifyContent::SPACE_BETWEEN,
        _ => JustifyContent::FLEX_START,
    };

    let align_items = match vs.align_items.as_deref() {
        Some("flex-start") => AlignItems::FLEX_START,
        Some("center") => AlignItems::CENTER,
        Some("flex-end") => AlignItems::FLEX_END,
        _ => AlignItems::STRETCH,
    };

    let flex_grow = vs
        .flex_grow
        .filter(|v| v.is_finite() && *v >= 0.0)
        .unwrap_or(0.0);
    let flex_shrink = vs
        .flex_shrink
        .filter(|v| v.is_finite() && *v >= 0.0)
        .unwrap_or(0.0);

    let (pad_h, pad_v) = extract_padding(&node.style);
    let gap_px = vs.gap.filter(|v| v.is_finite() && *v >= 0.0).unwrap_or(0.0);

    Style {
        display,
        position,
        flex_direction,
        justify_content,
        align_items,
        flex_grow,
        flex_shrink,
        size: Size {
            width: to_taffy_dimension(vs.width.as_ref()),
            height: to_taffy_dimension(vs.height.as_ref()),
        },
        inset: Rect {
            left: to_taffy_inset(vs.left),
            right: to_taffy_inset(vs.right),
            top: to_taffy_inset(vs.top),
            bottom: to_taffy_inset(vs.bottom),
        },
        padding: Rect {
            left: LengthPercentage::length(pad_h),
            right: LengthPercentage::length(pad_h),
            top: LengthPercentage::length(pad_v),
            bottom: LengthPercentage::length(pad_v),
        },
        gap: Size {
            width: LengthPercentage::length(gap_px),
            height: LengthPercentage::length(gap_px),
        },
        ..Style::DEFAULT
    }
}
