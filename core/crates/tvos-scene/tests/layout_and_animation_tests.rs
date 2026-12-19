use tvos_protocol::{DimensionValue, TextStyle, TouchDeltaFrame, ViewStyle};
use tvos_scene::{
    AnimatedProperty, PatchField, SceneGraph, SceneOp, StylePatch, TextMeasurer, ease_out_cubic,
    layout_text_lines,
};

#[test]
fn taffy_nested_row_column_percent_gap_and_cyrillic_text_wrapping() {
    let measurer = TextMeasurer::from_default_system_fonts();
    assert!(
        measurer.has_loaded_font(),
        "DejaVuSans.ttf should be present in WSL2"
    );

    let mut scene = SceneGraph::new(1920, 1080, measurer);
    scene.apply_ops(
        vec![
            SceneOp::CreateView {
                id: 1,
                style: ViewStyle {
                    flex_direction: Some("row".to_owned()),
                    width: Some(DimensionValue::Percent("50%".to_owned())),
                    height: Some(DimensionValue::Px(300.0)),
                    padding: Some(20.0),
                    gap: Some(16.0),
                    ..Default::default()
                },
            },
            SceneOp::CreateView {
                id: 2,
                style: ViewStyle {
                    width: Some(DimensionValue::Px(200.0)),
                    height: Some(DimensionValue::Percent("100%".to_owned())),
                    ..Default::default()
                },
            },
            SceneOp::CreateText {
                id: 3,
                text: "Перший національний телеканал України: прямий ефір та архів новин"
                    .to_owned(),
                style: TextStyle {
                    view: ViewStyle {
                        flex_grow: Some(1.0),
                        flex_shrink: Some(1.0),
                        ..Default::default()
                    },
                    font_size: Some(28.0),
                    ..Default::default()
                },
                max_lines: 2,
            },
            SceneOp::AppendChild {
                parent_id: 0,
                child_id: 1,
            },
            SceneOp::AppendChild {
                parent_id: 1,
                child_id: 2,
            },
            SceneOp::AppendChild {
                parent_id: 1,
                child_id: 3,
            },
        ],
        0,
    );

    let boxes = scene.ensure_layout().expect("compute layout");
    let row_box = boxes[&1];
    assert_eq!(row_box.width, 960.0);
    assert_eq!(row_box.height, 300.0);

    let left_box = boxes[&2];
    assert_eq!(left_box.x, 20.0);
    assert_eq!(left_box.y, 20.0);
    assert_eq!(left_box.width, 200.0);
    assert_eq!(left_box.height, 260.0);

    let text_box = boxes[&3];
    // 960 - 40 padding - 200 left - 16 gap = 704
    assert_eq!(text_box.x, 236.0);
    assert!((text_box.width - 704.0).abs() <= 1.0, "text width={}", text_box.width);
    assert!(text_box.height > 0.0);

    // Check Cyrillic ru/uk wrapping + U+2026 ellipsis directly
    let lines = layout_text_lines(
        "Новости дня и прямая трансляция: длинный заголовок программы для проверки переноса",
        280.0,
        2,
        26.0,
        400,
        scene.text_measurer(),
    );
    assert_eq!(lines.len(), 2);
    assert!(
        lines[1].ends_with('\u{2026}'),
        "expected trailing ellipsis U+2026, got {:?}",
        lines
    );
}

#[test]
fn dirty_layout_cache_skips_relayout_on_non_layout_style_keys() {
    let mut scene = SceneGraph::default();
    scene.apply_ops(
        vec![
            SceneOp::CreateView {
                id: 1,
                style: ViewStyle {
                    width: Some(DimensionValue::Px(320.0)),
                    height: Some(DimensionValue::Px(180.0)),
                    ..Default::default()
                },
            },
            SceneOp::AppendChild {
                parent_id: 0,
                child_id: 1,
            },
        ],
        0,
    );
    scene.ensure_layout().expect("initial layout");
    assert_eq!(scene.layout_pass_count(), 1);
    assert!(!scene.is_layout_dirty());

    // Update all NON_LAYOUT_STYLE_KEYS: relayout MUST be skipped
    scene.apply_ops(
        vec![SceneOp::UpdateStyle {
            id: 1,
            patch: StylePatch {
                background_color: PatchField::Set(0x1020_30FF),
                border_radius: PatchField::Set(16.0),
                border_width: PatchField::Set(3.0),
                border_color: PatchField::Set(0x00D2_C6FF),
                overflow: PatchField::Set("hidden".to_owned()),
                opacity: PatchField::Set(0.8),
                scale: PatchField::Set(1.06),
                translate_x: PatchField::Set(12.0),
                translate_y: PatchField::Set(-8.0),
                transition_ms: PatchField::Set(200),
                color: PatchField::Set(0xFFFF_FFFF),
                text_align: PatchField::Set("center".to_owned()),
                affects_layout: false,
                ..Default::default()
            },
        }],
        100,
    );

    assert!(!scene.is_layout_dirty());
    scene.ensure_layout().expect("cached layout");
    assert_eq!(scene.layout_pass_count(), 1);

    // Updating a layout key triggers relayout
    scene.apply_ops(
        vec![SceneOp::UpdateStyle {
            id: 1,
            patch: StylePatch {
                width: PatchField::Set(DimensionValue::Px(360.0)),
                affects_layout: true,
                ..Default::default()
            },
        }],
        150,
    );
    assert!(scene.is_layout_dirty());
    let boxes = scene.ensure_layout().expect("relayout");
    assert_eq!(boxes[&1].width, 360.0);
    assert_eq!(scene.layout_pass_count(), 2);
}

#[test]
fn ease_out_cubic_transitions_interpolate_in_rust_without_js() {
    assert!((ease_out_cubic(0.0) - 0.0).abs() < 1e-6);
    assert!((ease_out_cubic(0.5) - 0.875).abs() < 1e-6);
    assert!((ease_out_cubic(1.0) - 1.0).abs() < 1e-6);

    let mut scene = SceneGraph::default();
    scene.apply_ops(
        vec![
            SceneOp::CreateView {
                id: 10,
                style: ViewStyle {
                    width: Some(DimensionValue::Px(200.0)),
                    height: Some(DimensionValue::Px(120.0)),
                    opacity: Some(0.2),
                    scale: Some(1.0),
                    translate_x: Some(0.0),
                    translate_y: Some(20.0),
                    ..Default::default()
                },
            },
            SceneOp::AppendChild {
                parent_id: 0,
                child_id: 10,
            },
        ],
        0,
    );

    scene.apply_ops(
        vec![SceneOp::UpdateStyle {
            id: 10,
            patch: StylePatch {
                opacity: PatchField::Set(1.0),
                scale: PatchField::Set(1.08),
                translate_x: PatchField::Set(40.0),
                translate_y: PatchField::Set(0.0),
                transition_ms: PatchField::Set(200),
                ..Default::default()
            },
        }],
        1000,
    );

    // t = 0.0 (now = 1000)
    assert!((scene.animated_value(10, AnimatedProperty::Opacity, 1000).unwrap() - 0.2).abs() < 1e-5);
    assert!((scene.animated_value(10, AnimatedProperty::Scale, 1000).unwrap() - 1.0).abs() < 1e-5);

    // t = 0.5 (now = 1100, easeOutCubic(0.5) = 0.875)
    assert!((scene.animated_value(10, AnimatedProperty::Opacity, 1100).unwrap() - 0.9).abs() < 1e-4);
    assert!((scene.animated_value(10, AnimatedProperty::Scale, 1100).unwrap() - 1.07).abs() < 1e-4);
    assert!((scene.animated_value(10, AnimatedProperty::TranslateX, 1100).unwrap() - 35.0).abs() < 1e-4);
    assert!((scene.animated_value(10, AnimatedProperty::TranslateY, 1100).unwrap() - 2.5).abs() < 1e-4);

    // t = 1.0 (now = 1200)
    assert!((scene.animated_value(10, AnimatedProperty::Opacity, 1200).unwrap() - 1.0).abs() < 1e-5);
    assert!((scene.animated_value(10, AnimatedProperty::Scale, 1200).unwrap() - 1.08).abs() < 1e-5);
    assert!((scene.animated_value(10, AnimatedProperty::TranslateX, 1200).unwrap() - 40.0).abs() < 1e-5);
    assert!((scene.animated_value(10, AnimatedProperty::TranslateY, 1200).unwrap() - 0.0).abs() < 1e-5);
}

#[test]
fn virtual_cursor_overlay_updates_from_touch_delta() {
    let mut scene = SceneGraph::default();
    scene.apply_touch_delta(&TouchDeltaFrame {
        tap: true,
        phase_end: false,
        right_click: false,
        scroll: false,
        dx: 120,
        dy: -80,
    });
    let cursor = scene.cursor_overlay().expect("cursor visible");
    assert!(cursor.visible);
    assert!(cursor.pressed);
    assert_eq!(cursor.x, 960.0 + 120.0);
    assert_eq!(cursor.y, 540.0 - 80.0);

    scene.apply_touch_delta(&TouchDeltaFrame {
        tap: false,
        phase_end: true,
        right_click: false,
        scroll: false,
        dx: 10,
        dy: 20,
    });
    let cursor2 = scene.cursor_overlay().expect("cursor visible");
    assert!(!cursor2.pressed);
    assert_eq!(cursor2.x, 1090.0);
    assert_eq!(cursor2.y, 480.0);

    // Scroll / rightClick must NOT move pointer cursor (x, y)
    scene.apply_touch_delta(&TouchDeltaFrame {
        tap: false,
        phase_end: false,
        right_click: false,
        scroll: true,
        dx: 150,
        dy: 150,
    });
    scene.apply_touch_delta(&TouchDeltaFrame {
        tap: false,
        phase_end: false,
        right_click: true,
        scroll: false,
        dx: -80,
        dy: 40,
    });
    let cursor3 = scene.cursor_overlay().expect("cursor visible");
    assert_eq!(cursor3.x, 1090.0);
    assert_eq!(cursor3.y, 480.0);

    // tap && phase_end in same frame leaves pressed = false
    scene.apply_touch_delta(&TouchDeltaFrame {
        tap: true,
        phase_end: true,
        right_click: false,
        scroll: false,
        dx: 0,
        dy: 0,
    });
    assert!(!scene.cursor_overlay().unwrap().pressed);
}

#[test]
fn reusing_attached_node_ids_detaches_cleanly_without_taffy_panic() {
    let mut scene = SceneGraph::default();
    scene.apply_ops(
        vec![
            SceneOp::CreateView {
                id: 1,
                style: ViewStyle {
                    width: Some(DimensionValue::Px(400.0)),
                    height: Some(DimensionValue::Px(200.0)),
                    ..Default::default()
                },
            },
            SceneOp::AppendChild {
                parent_id: 0,
                child_id: 1,
            },
            SceneOp::CreateView {
                id: 2,
                style: ViewStyle {
                    width: Some(DimensionValue::Px(100.0)),
                    height: Some(DimensionValue::Px(50.0)),
                    ..Default::default()
                },
            },
            SceneOp::AppendChild {
                parent_id: 1,
                child_id: 2,
            },
        ],
        0,
    );
    scene.ensure_layout().expect("initial layout");

    // Reuse attached node IDs 2 and 1 with new node types and re-attach
    scene.apply_ops(
        vec![
            SceneOp::CreateText {
                id: 2,
                text: "Reused ID".to_owned(),
                style: TextStyle::default(),
                max_lines: 1,
            },
            SceneOp::CreateImage {
                id: 1,
                src: "cache://logo/reused".to_owned(),
                style: ViewStyle {
                    width: Some(DimensionValue::Px(220.0)),
                    height: Some(DimensionValue::Px(110.0)),
                    ..Default::default()
                },
            },
            SceneOp::AppendChild {
                parent_id: 0,
                child_id: 1,
            },
            SceneOp::AppendChild {
                parent_id: 0,
                child_id: 2,
            },
        ],
        10,
    );

    assert_eq!(scene.node(0).unwrap().children, vec![1, 2]);
    let boxes = scene.ensure_layout().expect("relayout after ID reuse must not panic");
    assert_eq!(boxes[&1].width, 220.0);
    assert!(boxes[&2].visible);
}
