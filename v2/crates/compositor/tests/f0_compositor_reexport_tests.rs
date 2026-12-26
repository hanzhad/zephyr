//! Wave 0 (`F0`) contract tests for `compositor`.
//!
//! Verifies `compositor::CompositorMode` re-exports `contracts::display::CompositorMode`
//! (same type as `display::CompositorMode`, breaking the `display <-> compositor` cycle).

use compositor::CompositorMode;

#[test]
fn compositor_reexports_canonical_compositor_mode() {
    let from_compositor: CompositorMode = CompositorMode::VideoOnly;
    let as_contracts: contracts::display::CompositorMode = from_compositor;
    let as_display: display::CompositorMode = as_contracts;

    assert_eq!(as_display, contracts::display::CompositorMode::VideoOnly);
    assert_eq!(
        CompositorMode::UiOnly,
        contracts::display::CompositorMode::UiOnly
    );
    assert_eq!(
        CompositorMode::VideoWithOsd,
        contracts::display::CompositorMode::VideoWithOsd
    );
}
