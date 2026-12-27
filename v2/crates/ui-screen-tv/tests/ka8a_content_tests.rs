//! Acceptance tests for KA-8a dynamic `TvScreenContent` rendering in `ui-screen-tv`.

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

const LIST_SCREENS: [TvScreen; 4] = [
    TvScreen::Home,
    TvScreen::Channels,
    TvScreen::Movies,
    TvScreen::Catalog,
];

fn assert_content_traits<T: Clone + std::fmt::Debug + Default + PartialEq + Eq>() {}

fn collect_texts(node: &SceneNode, out: &mut Vec<(String, u32, u32)>) {
    match node {
        SceneNode::Text { text, x, y, .. } => out.push((text.clone(), *x, *y)),
        SceneNode::Group { children } | SceneNode::Clip { children, .. } => {
            for child in children {
                collect_texts(child, out);
            }
        }
        _ => {}
    }
}

fn collect_accent_rects(node: &SceneNode, out: &mut Vec<RectU32>) {
    match node {
        SceneNode::Rect { dst, color, .. } if *color == ACCENT => out.push(*dst),
        SceneNode::Group { children } | SceneNode::Clip { children, .. } => {
            for child in children {
                collect_accent_rects(child, out);
            }
        }
        _ => {}
    }
}

fn sample_content(focused_index: usize) -> TvScreenContent {
    TvScreenContent {
        section_title: "Избранное".to_string(),
        items: vec![
            TvCardItem {
                id: "item-1".to_string(),
                title: "Интерстеллар".to_string(),
                subtitle: "Sci-Fi • 2014".to_string(),
            },
            TvCardItem {
                id: "item-2".to_string(),
                title: "Blade Runner 2049".to_string(),
                subtitle: "Нео-нуар • 2017".to_string(),
            },
            TvCardItem {
                id: "item-3".to_string(),
                title: "Первый канал HD".to_string(),
                subtitle: "Новости • Live".to_string(),
            },
        ],
        focused_index,
        volume: 65,
        muted: false,
        playback_status: "playing".to_string(),
        now_playing: Some("Интерстеллар".to_string()),
    }
}

#[test]
fn tv_screen_content_and_card_item_types_and_defaults() {
    assert_content_traits::<TvScreenContent>();

    let default_content = TvScreenContent::default();
    assert!(default_content.section_title.is_empty());
    assert!(default_content.items.is_empty());
    assert_eq!(default_content.focused_index, 0);
    assert_eq!(default_content.now_playing, None);

    let item = TvCardItem {
        id: "ch-1".to_string(),
        title: "Матрица".to_string(),
        subtitle: "Sci-Fi • 1999".to_string(),
    };
    let mut host = TvScreenHost::new(ViewportSpec {
        width: 1920,
        height: 1080,
        surface_epoch: 1,
    });
    host.set_content(TvScreenContent {
        section_title: "Movies".to_string(),
        items: vec![item],
        focused_index: 0,
        volume: 50,
        muted: true,
        playback_status: "paused".to_string(),
        now_playing: None,
    });
}

#[test]
fn empty_and_default_content_keeps_scene_and_frame_output_unchanged() {
    let vp = ViewportSpec {
        width: 1920,
        height: 1080,
        surface_epoch: 1,
    };
    let mut host = TvScreenHost::new(vp);

    for screen in LIST_SCREENS {
        let base_scene = host.build_scene(screen);
        let base_frame = host.build_frame(screen, 10);

        host.set_content(TvScreenContent::default());
        assert_eq!(
            host.build_scene(screen),
            base_scene,
            "{screen:?} scene must stay unchanged for default TvScreenContent"
        );
        assert_eq!(
            host.build_frame(screen, 10),
            base_frame,
            "{screen:?} frame must stay unchanged for default TvScreenContent"
        );
    }
}

#[test]
fn non_empty_content_renders_cyrillic_and_latin_titles_on_hero_and_grid() {
    let vp = ViewportSpec {
        width: 1920,
        height: 1080,
        surface_epoch: 1,
    };
    let content = sample_content(1);
    let mut host = TvScreenHost::new(vp);
    host.set_content(content.clone());

    let focused = &content.items[content.focused_index];

    for screen in LIST_SCREENS {
        let scene = host.build_scene(screen);
        let mut texts = Vec::new();
        collect_texts(&scene, &mut texts);

        for item in &content.items {
            assert!(
                texts.iter().any(|(t, _, _)| t == &item.title),
                "{screen:?} missing item title {:?} in SceneNode::Text: {texts:?}",
                item.title
            );
        }

        assert!(
            texts.iter().any(|(t, _, _)| t == &focused.subtitle),
            "{screen:?} missing focused item subtitle {:?} in hero/header: {texts:?}",
            focused.subtitle
        );

        let hero_focused_hits = texts
            .iter()
            .filter(|(t, _, y)| t == &focused.title && *y < vp.height / 2)
            .count();
        assert!(
            hero_focused_hits >= 1,
            "{screen:?} expected focused title {:?} in upper hero region (y < {}), got texts: {texts:?}",
            focused.title,
            vp.height / 2
        );
    }
}

#[test]
fn left_rail_renders_section_labels_when_content_present() {
    let vp = ViewportSpec {
        width: 1920,
        height: 1080,
        surface_epoch: 1,
    };
    let mut host = TvScreenHost::new(vp);
    host.set_content(sample_content(0));

    let expected_labels = ["Home", "Channels", "Movies", "Search", "Settings"];
    for screen in LIST_SCREENS {
        let scene = host.build_scene(screen);
        let mut texts = Vec::new();
        collect_texts(&scene, &mut texts);

        for label in expected_labels {
            assert!(
                texts.iter().any(|(t, _, _)| t == label),
                "{screen:?} left rail missing label {label:?}: {texts:?}"
            );
        }
    }
}

#[test]
fn accent_focus_border_moves_with_focused_index() {
    let vp = ViewportSpec {
        width: 1920,
        height: 1080,
        surface_epoch: 1,
    };
    let mut host = TvScreenHost::new(vp);

    for screen in LIST_SCREENS {
        host.set_content(sample_content(0));
        let mut rects_0 = Vec::new();
        let scene_0 = host.build_scene(screen);
        collect_accent_rects(&scene_0, &mut rects_0);

        host.set_content(sample_content(1));
        let mut rects_1 = Vec::new();
        let scene_1 = host.build_scene(screen);
        collect_accent_rects(&scene_1, &mut rects_1);

        host.set_content(sample_content(2));
        let mut rects_2 = Vec::new();
        let scene_2 = host.build_scene(screen);
        collect_accent_rects(&scene_2, &mut rects_2);

        assert!(
            !rects_0.is_empty(),
            "{screen:?} must render #38BDF8 accent focus border for focused_index=0"
        );
        assert!(
            !rects_1.is_empty(),
            "{screen:?} must render #38BDF8 accent focus border for focused_index=1"
        );
        assert!(
            !rects_2.is_empty(),
            "{screen:?} must render #38BDF8 accent focus border for focused_index=2"
        );

        assert_ne!(
            rects_0, rects_1,
            "{screen:?} #38BDF8 focus border must move between focused_index=0 and 1"
        );
        assert_ne!(
            rects_1, rects_2,
            "{screen:?} #38BDF8 focus border must move between focused_index=1 and 2"
        );
    }
}

#[test]
fn out_of_range_focused_index_renders_items_without_panicking() {
    let vp = ViewportSpec {
        width: 1920,
        height: 1080,
        surface_epoch: 1,
    };
    let content = sample_content(99);
    let mut host = TvScreenHost::new(vp);
    host.set_content(content.clone());

    let scene = host.build_scene(TvScreen::Home);
    let frame = host.build_frame(TvScreen::Home, 1);
    assert!(!frame.ops.is_empty());

    let mut texts = Vec::new();
    collect_texts(&scene, &mut texts);
    for item in &content.items {
        assert!(
            texts.iter().any(|(t, _, _)| t == &item.title),
            "Home missing item title {:?} with out-of-range focused_index",
            item.title
        );
    }
}
