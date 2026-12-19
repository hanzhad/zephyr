use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use tvos_protocol::{DimensionValue, TextStyle, ViewStyle};

/// Style keys whose modification does NOT invalidate Taffy Flexbox layout.
pub const NON_LAYOUT_STYLE_KEYS: &[&str] = &[
    "backgroundColor",
    "borderRadius",
    "borderWidth",
    "borderColor",
    "overflow",
    "opacity",
    "scale",
    "translateX",
    "translateY",
    "transitionMs",
    "color",
    "textAlign",
];

/// Returns `true` if `key` is in `NON_LAYOUT_STYLE_KEYS`.
pub fn is_non_layout_style_key(key: &str) -> bool {
    NON_LAYOUT_STYLE_KEYS.contains(&key)
}

/// Tri-state patch field supporting explicit `null` / `undefined` resets in `UPDATE_STYLE`.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum PatchField<T> {
    #[default]
    Unchanged,
    Reset,
    Set(T),
}

impl<T> PatchField<T> {
    pub fn apply_to(self, target: &mut Option<T>) {
        match self {
            Self::Unchanged => {}
            Self::Reset => *target = None,
            Self::Set(val) => *target = Some(val),
        }
    }

    pub fn is_set_or_reset(&self) -> bool {
        !matches!(self, Self::Unchanged)
    }
}

/// Incremental patch applied by `SceneOp::UpdateStyle` (`op = 4`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StylePatch {
    pub display: PatchField<String>,
    pub position: PatchField<String>,
    pub flex_direction: PatchField<String>,
    pub justify_content: PatchField<String>,
    pub align_items: PatchField<String>,
    pub flex_grow: PatchField<f32>,
    pub flex_shrink: PatchField<f32>,
    pub width: PatchField<DimensionValue>,
    pub height: PatchField<DimensionValue>,
    pub top: PatchField<f32>,
    pub left: PatchField<f32>,
    pub right: PatchField<f32>,
    pub bottom: PatchField<f32>,
    pub padding: PatchField<f32>,
    pub padding_horizontal: PatchField<f32>,
    pub padding_vertical: PatchField<f32>,
    pub gap: PatchField<f32>,
    pub background_color: PatchField<u32>,
    pub border_radius: PatchField<f32>,
    pub border_width: PatchField<f32>,
    pub border_color: PatchField<u32>,
    pub overflow: PatchField<String>,
    pub opacity: PatchField<f32>,
    pub scale: PatchField<f32>,
    pub translate_x: PatchField<f32>,
    pub translate_y: PatchField<f32>,
    pub transition_ms: PatchField<u32>,
    pub color: PatchField<u32>,
    pub font_size: PatchField<f32>,
    pub font_weight: PatchField<u16>,
    pub text_align: PatchField<String>,
    /// True if the JS patch object included any key outside `NON_LAYOUT_STYLE_KEYS`.
    pub affects_layout: bool,
}

impl StylePatch {
    /// Applies the patch to a node's `TextStyle` and returns `true` if layout is affected.
    pub fn apply_to(self, style: &mut TextStyle) -> bool {
        let layout_dirty = self.affects_layout
            || self.display.is_set_or_reset()
            || self.position.is_set_or_reset()
            || self.flex_direction.is_set_or_reset()
            || self.justify_content.is_set_or_reset()
            || self.align_items.is_set_or_reset()
            || self.flex_grow.is_set_or_reset()
            || self.flex_shrink.is_set_or_reset()
            || self.width.is_set_or_reset()
            || self.height.is_set_or_reset()
            || self.top.is_set_or_reset()
            || self.left.is_set_or_reset()
            || self.right.is_set_or_reset()
            || self.bottom.is_set_or_reset()
            || self.padding.is_set_or_reset()
            || self.padding_horizontal.is_set_or_reset()
            || self.padding_vertical.is_set_or_reset()
            || self.gap.is_set_or_reset()
            || self.font_size.is_set_or_reset()
            || self.font_weight.is_set_or_reset();

        self.display.apply_to(&mut style.view.display);
        self.position.apply_to(&mut style.view.position);
        self.flex_direction.apply_to(&mut style.view.flex_direction);
        self.justify_content.apply_to(&mut style.view.justify_content);
        self.align_items.apply_to(&mut style.view.align_items);
        self.flex_grow.apply_to(&mut style.view.flex_grow);
        self.flex_shrink.apply_to(&mut style.view.flex_shrink);
        self.width.apply_to(&mut style.view.width);
        self.height.apply_to(&mut style.view.height);
        self.top.apply_to(&mut style.view.top);
        self.left.apply_to(&mut style.view.left);
        self.right.apply_to(&mut style.view.right);
        self.bottom.apply_to(&mut style.view.bottom);
        self.padding.apply_to(&mut style.view.padding);
        self.padding_horizontal
            .apply_to(&mut style.view.padding_horizontal);
        self.padding_vertical
            .apply_to(&mut style.view.padding_vertical);
        self.gap.apply_to(&mut style.view.gap);
        self.background_color
            .apply_to(&mut style.view.background_color);
        self.border_radius.apply_to(&mut style.view.border_radius);
        self.border_width.apply_to(&mut style.view.border_width);
        self.border_color.apply_to(&mut style.view.border_color);
        self.overflow.apply_to(&mut style.view.overflow);
        self.opacity.apply_to(&mut style.view.opacity);
        self.scale.apply_to(&mut style.view.scale);
        self.translate_x.apply_to(&mut style.view.translate_x);
        self.translate_y.apply_to(&mut style.view.translate_y);
        self.transition_ms.apply_to(&mut style.view.transition_ms);

        self.color.apply_to(&mut style.color);
        self.font_size.apply_to(&mut style.font_size);
        self.font_weight.apply_to(&mut style.font_weight);
        self.text_align.apply_to(&mut style.text_align);

        layout_dirty
    }

    pub fn touched_animated_properties(&self) -> [bool; 4] {
        [
            self.opacity.is_set_or_reset(),
            self.scale.is_set_or_reset(),
            self.translate_x.is_set_or_reset(),
            self.translate_y.is_set_or_reset(),
        ]
    }
}

/// Scene mutation operations emitted by `@tvos/reconciler` (`SceneOp` tuples `1..=10`).
#[derive(Debug, Clone, PartialEq)]
pub enum SceneOp {
    /// `[1, id, style]`
    CreateView { id: u64, style: ViewStyle },
    /// `[2, id, text, style, maxLines]`
    CreateText {
        id: u64,
        text: String,
        style: TextStyle,
        max_lines: u32,
    },
    /// `[3, id, src, style]`
    CreateImage {
        id: u64,
        src: String,
        style: ViewStyle,
    },
    /// `[4, id, stylePatch]`
    UpdateStyle { id: u64, patch: StylePatch },
    /// `[5, id, text]`
    UpdateText { id: u64, text: String },
    /// `[6, id, src]`
    UpdateImage { id: u64, src: String },
    /// `[7, parentId, childId]`
    AppendChild { parent_id: u64, child_id: u64 },
    /// `[8, parentId, childId, beforeId]`
    InsertBefore {
        parent_id: u64,
        child_id: u64,
        before_id: u64,
    },
    /// `[9, parentId, childId]`
    RemoveChild { parent_id: u64, child_id: u64 },
    /// `[10, id]`
    DestroyNode { id: u64 },
}

/// Properties interpolated on the Rust render loop via `easeOutCubic`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AnimatedProperty {
    Opacity,
    Scale,
    TranslateX,
    TranslateY,
}

pub const ALL_ANIMATED_PROPERTIES: [AnimatedProperty; 4] = [
    AnimatedProperty::Opacity,
    AnimatedProperty::Scale,
    AnimatedProperty::TranslateX,
    AnimatedProperty::TranslateY,
];

/// Active property transition interpolated in Rust without calling QuickJS.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransitionEntry {
    pub from: f32,
    pub to: f32,
    pub start_ms: i64,
    pub duration_ms: u32,
}

/// Cubic ease-out curve `1 - (1 - clamp(t, 0, 1))^3`.
pub fn ease_out_cubic(t: f64) -> f64 {
    let clamped = t.clamp(0.0, 1.0);
    1.0 - (1.0 - clamped).powi(3)
}

/// Evaluates `entry` at timestamp `now_ms`.
pub fn interpolate_transition(entry: &TransitionEntry, now_ms: i64) -> f32 {
    if entry.duration_ms == 0 || now_ms >= entry.start_ms.saturating_add(i64::from(entry.duration_ms)) {
        return entry.to;
    }
    if now_ms <= entry.start_ms {
        return entry.from;
    }
    let elapsed = (now_ms - entry.start_ms) as f64;
    let duration = f64::from(entry.duration_ms);
    let factor = ease_out_cubic(elapsed / duration);
    (f64::from(entry.from) + (f64::from(entry.to) - f64::from(entry.from)) * factor) as f32
}

pub fn default_animated_value(prop: AnimatedProperty) -> f32 {
    match prop {
        AnimatedProperty::Opacity | AnimatedProperty::Scale => 1.0,
        AnimatedProperty::TranslateX | AnimatedProperty::TranslateY => 0.0,
    }
}

pub fn static_animated_value(style: &TextStyle, prop: AnimatedProperty) -> f32 {
    let raw = match prop {
        AnimatedProperty::Opacity => style.view.opacity,
        AnimatedProperty::Scale => style.view.scale,
        AnimatedProperty::TranslateX => style.view.translate_x,
        AnimatedProperty::TranslateY => style.view.translate_y,
    };
    match raw {
        Some(v) if v.is_finite() => v,
        _ => default_animated_value(prop),
    }
}

pub fn node_animated_value(
    style: &TextStyle,
    transitions: &BTreeMap<AnimatedProperty, TransitionEntry>,
    prop: AnimatedProperty,
    now_ms: i64,
) -> f32 {
    if let Some(entry) = transitions.get(&prop) {
        interpolate_transition(entry, now_ms)
    } else {
        static_animated_value(style, prop)
    }
}
