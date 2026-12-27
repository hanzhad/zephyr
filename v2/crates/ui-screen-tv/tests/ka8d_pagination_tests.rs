//! Acceptance tests for KA-8d 4x2 paginated card grid and per-card `SceneNode::Clip`.

use contracts::common::RectU32;
use contracts::display::{ColorRgba, ViewportSpec};
use ui_scene_ir::SceneNode;
use ui_screen_tv::{TvCardItem, TvScreen, TvScreenContent, TvScreenHost};

const ACCENT: ColorRgba = ColorRgba {
    r: 56,
    g: 189,
    b: 248,
    a: 255,
};

const VP_1080P: ViewportSpec = ViewportSpec {
    width: 1920,
    height: 1080,
    surface_epoch: 1,
};

const LIST_SCREENS: [TvScreen; 4] = [
    TvScreen::Home,
    TvScreen::Channels,
    TvScreen::Movies,
    TvScreen::Catalog,
];

fn item_title(idx: usize) -> String {
    format!("Item {idx:02}")
}

fn make_content(count: usize, focused_index: usize) -> TvScreenContent {
    let items = (0..count)
        .map(|idx| TvCardItem {
            id: format!("id-{idx:02}"),
            title: item_title(idx),
            subtitle: format!("Subtitle {idx:02}"),
        })
        .collect();
    TvScreenContent {
        section_title: "Catalog".to_string(),
        items,
        focused_index,
        volume: 60,
        muted: false,
        playback_status: "idle".to_string(),
        now_playing: None,
    }
}

fn find_shelf_clip(scene: &SceneNode, rail_w: u32) -> (&RectU32, &[SceneNode]) {
    match scene {
        SceneNode::Group { children } => children
            .iter()
            .find_map(|child| match child {
                SceneNode::Clip { rect, children } if rect.x >= rail_w => {
                    Some((rect, children.as_slice()))
                }
                _ => None,
            })
            .expect("expected a shelf SceneNode::Clip to the right of the left rail"),
        other => panic!("expected top-level SceneNode::Group, got {other:?}"),
    }
}

fn collect_clips<'a>(nodes: &'a [SceneNode], out: &mut Vec<(&'a RectU32, &'a [SceneNode])>) {
    for node in nodes {
        match node {
            SceneNode::Clip { rect, children } => {
                out.push((rect, children.as_slice()));
                collect_clips(children, out);
            }
            SceneNode::Group { children } => collect_clips(children, out),
            _ => {}
        }
    }
}

fn collect_texts_from_slice(nodes: &[SceneNode], out: &mut Vec<String>) {
    for node in nodes {
        match node {
            SceneNode::Text { text, .. } => out.push(text.clone()),
            SceneNode::Group { children } | SceneNode::Clip { children, .. } => {
                collect_texts_from_slice(children, out);
            }
            _ => {}
        }
    }
}

fn collect_accent_rects_from_slice(nodes: &[SceneNode], out: &mut Vec<RectU32>) {
    for node in nodes {
        match node {
            SceneNode::Rect { dst, color, .. } if *color == ACCENT => out.push(*dst),
            SceneNode::Group { children } | SceneNode::Clip { children, .. } => {
                collect_accent_rects_from_slice(children, out);
            }
            _ => {}
        }
    }
}

fn rect_contains(outer: &RectU32, inner: &RectU32) -> bool {
    inner.x >= outer.x
        && inner.y >= outer.y
        && inner.x.saturating_add(inner.width) <= outer.x.saturating_add(outer.width)
        && inner.y.saturating_add(inner.height) <= outer.y.saturating_add(outer.height)
}

#[test]
fn twenty_items_render_at_most_eight_cards_on_shelf() {
    let rail_w = VP_1080P.width / 6;
    let mut host = TvScreenHost::new(VP_1080P);
    host.set_content(make_content(20, 0));

    for screen in LIST_SCREENS {
        let scene = host.build_scene(screen);
        let (_, shelf_children) = find_shelf_clip(&scene, rail_w);
        let mut shelf_texts = Vec::new();
        collect_texts_from_slice(shelf_children, &mut shelf_texts);

        let rendered_titles: Vec<usize> = (0..20)
            .filter(|idx| shelf_texts.iter().any(|t| t == &item_title(*idx)))
            .collect();

        assert_eq!(
            rendered_titles.len(),
            8,
            "{screen:?} must render at most 8 cards (4x2 page) for 20 items, got {}: {rendered_titles:?}",
            rendered_titles.len()
        );
    }
}

#[test]
fn each_rendered_card_is_wrapped_in_clip_with_min_height() {
    let rail_w = VP_1080P.width / 6;
    let mut host = TvScreenHost::new(VP_1080P);
    host.set_content(make_content(20, 0));

    for screen in LIST_SCREENS {
        let scene = host.build_scene(screen);
        let (_, shelf_children) = find_shelf_clip(&scene, rail_w);
        let mut card_clips = Vec::new();
        collect_clips(shelf_children, &mut card_clips);

        assert_eq!(
            card_clips.len(),
            8,
            "{screen:?} expected 8 per-card SceneNode::Clip nodes inside shelf, got {}",
            card_clips.len()
        );

        for (clip_idx, (clip_rect, clip_children)) in card_clips.iter().enumerate() {
            assert!(
                clip_rect.height >= 180,
                "{screen:?} card clip {clip_idx} height must be >= 180px (no collapsed strips), got {}",
                clip_rect.height
            );
            let mut texts = Vec::new();
            collect_texts_from_slice(clip_children, &mut texts);
            assert!(
                texts.iter().any(|t| t.starts_with("Item ")),
                "{screen:?} card clip {clip_idx} must contain its card title text, got {texts:?}"
            );
        }
    }
}

#[test]
fn page_zero_shows_items_0_to_7_with_focus_border_inside_card_0_clip() {
    let rail_w = VP_1080P.width / 6;
    let mut host = TvScreenHost::new(VP_1080P);
    host.set_content(make_content(20, 0));

    for screen in LIST_SCREENS {
        let scene = host.build_scene(screen);
        let (_, shelf_children) = find_shelf_clip(&scene, rail_w);
        let mut shelf_texts = Vec::new();
        collect_texts_from_slice(shelf_children, &mut shelf_texts);

        for idx in 0..8 {
            assert!(
                shelf_texts.iter().any(|t| t == &item_title(idx)),
                "{screen:?} page 0 missing expected item {:?}",
                item_title(idx)
            );
        }
        for idx in 8..20 {
            assert!(
                !shelf_texts.iter().any(|t| t == &item_title(idx)),
                "{screen:?} page 0 must exclude off-page item {:?}",
                item_title(idx)
            );
        }

        let mut card_clips = Vec::new();
        collect_clips(shelf_children, &mut card_clips);
        assert_eq!(card_clips.len(), 8, "{screen:?} expected 8 card clips on page 0");
        card_clips.sort_by_key(|(rect, _)| (rect.y, rect.x));

        let (card_0_rect, card_0_children) = card_clips[0];
        let mut card_0_texts = Vec::new();
        collect_texts_from_slice(card_0_children, &mut card_0_texts);
        assert!(
            card_0_texts.iter().any(|t| t == &item_title(0)),
            "{screen:?} slot 0 clip must contain {:?}, got {card_0_texts:?}",
            item_title(0)
        );

        let mut accent_rects = Vec::new();
        collect_accent_rects_from_slice(shelf_children, &mut accent_rects);
        assert!(
            !accent_rects.is_empty(),
            "{screen:?} shelf must contain #38BDF8 focus border rects for focused_index=0"
        );
        for accent in &accent_rects {
            assert!(
                rect_contains(card_0_rect, accent),
                "{screen:?} #38BDF8 focus border {accent:?} must sit inside card 0 clip {card_0_rect:?}"
            );
        }
    }
}

#[test]
fn page_one_shows_items_8_to_15_with_focus_border_inside_item_10_clip() {
    let rail_w = VP_1080P.width / 6;
    let mut host = TvScreenHost::new(VP_1080P);
    host.set_content(make_content(20, 10));

    for screen in LIST_SCREENS {
        let scene = host.build_scene(screen);
        let (_, shelf_children) = find_shelf_clip(&scene, rail_w);
        let mut shelf_texts = Vec::new();
        collect_texts_from_slice(shelf_children, &mut shelf_texts);

        for idx in 8..16 {
            assert!(
                shelf_texts.iter().any(|t| t == &item_title(idx)),
                "{screen:?} page 1 missing expected item {:?}",
                item_title(idx)
            );
        }
        for idx in (0..8).chain(16..20) {
            assert!(
                !shelf_texts.iter().any(|t| t == &item_title(idx)),
                "{screen:?} page 1 must exclude off-page item {:?}",
                item_title(idx)
            );
        }

        let mut card_clips = Vec::new();
        collect_clips(shelf_children, &mut card_clips);
        assert_eq!(card_clips.len(), 8, "{screen:?} expected 8 card clips on page 1");
        card_clips.sort_by_key(|(rect, _)| (rect.y, rect.x));

        // Item 10 is slot 2 of page 1 (items 8..16).
        let (slot_2_rect, slot_2_children) = card_clips[2];
        let mut slot_2_texts = Vec::new();
        collect_texts_from_slice(slot_2_children, &mut slot_2_texts);
        assert!(
            slot_2_texts.iter().any(|t| t == &item_title(10)),
            "{screen:?} page 1 slot 2 clip must contain {:?}, got {slot_2_texts:?}",
            item_title(10)
        );

        let mut accent_rects = Vec::new();
        collect_accent_rects_from_slice(shelf_children, &mut accent_rects);
        assert!(
            !accent_rects.is_empty(),
            "{screen:?} shelf must contain #38BDF8 focus border rects for focused_index=10"
        );
        for accent in &accent_rects {
            assert!(
                rect_contains(slot_2_rect, accent),
                "{screen:?} #38BDF8 focus border {accent:?} must sit inside item 10 clip {slot_2_rect:?}"
            );
        }
    }
}

#[test]
fn eight_or_fewer_items_all_render_on_page_zero() {
    let rail_w = VP_1080P.width / 6;
    let mut host = TvScreenHost::new(VP_1080P);

    for count in [1usize, 3, 8] {
        host.set_content(make_content(count, 0));
        let scene = host.build_scene(TvScreen::Home);
        let (_, shelf_children) = find_shelf_clip(&scene, rail_w);
        let mut shelf_texts = Vec::new();
        collect_texts_from_slice(shelf_children, &mut shelf_texts);

        for idx in 0..count {
            assert!(
                shelf_texts.iter().any(|t| t == &item_title(idx)),
                "count={count}: Home page 0 missing expected item {:?}",
                item_title(idx)
            );
        }

        let mut card_clips = Vec::new();
        collect_clips(shelf_children, &mut card_clips);
        assert_eq!(
            card_clips.len(),
            count,
            "count={count}: expected {count} per-card SceneNode::Clip nodes on page 0, got {}",
            card_clips.len()
        );
        for (clip_idx, (clip_rect, _)) in card_clips.iter().enumerate() {
            assert!(
                clip_rect.height >= 180,
                "count={count}: card clip {clip_idx} height must be >= 180px, got {}",
                clip_rect.height
            );
        }
    }
}
