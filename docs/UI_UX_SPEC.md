# Zephyr V2 UI/UX Specification

**Status:** Approved for Implementation (`READY_FOR_OWNER`)
**Target Surfaces:** `ui-screen-tv` (10-foot Raspberry Pi 3B+ HDMI), `ui-simulator` (PC parity harness), `ui-remote-pwa` (mobile browser DOM)
**Companion Spec:** [ARCHITECTURE_V2.md](./ARCHITECTURE_V2.md)

---

## 1. 10-Foot TV D-Pad Navigation Rules

All TV navigation runs inside the pure, provider-agnostic `ui-focus` state machine (`FocusStateMachine`). It uses deterministic D-pad transitions with zero DOM, timer, or provider-name dependencies.

### 1.1 Two-Pane Master-Detail Settings
- Settings uses a 2-pane Master-Detail layout: **Categories pane** (left) and **Options pane** (right).
- While focus is in the **Categories pane**, `UP` and `DOWN` MUST move strictly between categories. `DOWN` MUST NOT jump into the Options pane.
- `RIGHT` or `OK` enters the **Options pane** for the active category.
- `LEFT` or `BACK` returns focus from the Options pane to the active item in the Categories pane.

### 1.2 Symmetric Rail and Grid Navigation
- Horizontal rails and vertical grids use symmetric spatial rules: `LEFT`/`RIGHT` step along the row, `UP`/`DOWN` step between adjacent rows or rails.
- Each rail and grid stores its last focused index in focus memory.
- Returning to a rail or grid restores the last focused index, clamped to `[0, itemCount - 1]` if the catalog list shrinks.

### 1.3 `BackStack` Exact Card Restore
- Navigating forward (`Home -> Movies -> Detail -> Play`) pushes the exact `(screen, railId, cardIndex, itemKey)` entry onto `BackStack`.
- Pressing `BACK` from the player (after playback returns to `Idle`) restores focus to the exact originating card, not to the top of the screen or rail index `0`.
- `BACK` at the root screen (`Home` with empty `BackStack`) does not underflow or exit the process.

---

## 2. `BACK` Routing in `Resolving` and `Playing`

Playback cancellation is owned by the Kernel, never by local UI state.

- Reducer signature:
  `reduceFocus(state, key, tree, playbackPhase) -> { state, effects }`
  where `playbackPhase` is `'Idle' | 'Resolving' | 'Playing' | 'Paused' | 'Buffering'`.
- When `playbackPhase !== 'Idle'` (explicitly including `Resolving`, even while `display_mode == UiOnly`):
  - `BACK` MUST emit `FocusEffect::DispatchKernel(Stop { expected_gen })`.
  - `BACK` MUST NOT pop `routeStack` locally.
  - `BACK` MUST NOT mutate `display_mode` locally.
- When `playbackPhase === 'Idle'`:
  - `BACK` pops `BackStack` and restores the previous screen and card focus.
- Hardware `BACK` (`OsEvent::HardwareKey(KeyCode::Back)` from HDMI-CEC `hal-cec` or USB/IR/BT `evdev` `hal-input`) is intercepted in `kernel-router`'s Fast Mutation Lane (`< 5 ms`):
  - In `Playing { g }`: transitions atomically to `Idle` (`DisplayMode::UiOnly`), flushes progress (`flush=true`), stops `player-mpv`, and sets `UiOnly`.
  - In `Resolving { g }`: transitions atomically to `Idle` (`DisplayMode::UiOnly`) and cancels the in-flight resolve token.
  - In `Error`: transitions to `Idle` (`DisplayMode::UiOnly`).
  - In `Idle`: forwards `KernelEvent::HardwareKey(KeyCode::Back)` to `ui-focus`.

---

## 3. Player OSD Behavior

- **No corner clock:** Do NOT render a wall-clock time indicator in any corner of the video player.
- **Clean auto-hide OSD:** The player overlay (`PlayerOsd`) shows title, playback state, progress bar, and track/audio controls on user input, then auto-hides to clean `VideoOnly` mode after inactivity.
- **Video-only invariant:** When `DisplayMode == VideoOnly`, `compositor` MUST issue `0` UI draw calls.
- **No `has_visible_osd` in `UiFrame`:** OSD visibility is derived strictly from the Kernel's `DisplayMode`, never from a UI-side flag.

---

## 4. Visual Budget & Strict `[gpu/blur]` Policy

Raspberry Pi 3B+ VideoCore IV runs GLES 2.0 with a `64 MiB` GPU texture LRU budget. All TV packages MUST stay within this fixed rendering budget.

### 4.1 Fonts and Gradients
- **Single bundled font:** Use `DejaVuSans` exclusively on TV. `ui-scene-ir` rasterizes glyph pages as `TextureFormat::Alpha8` (`4x` smaller than RGBA8 in VRAM) and lowers glyphs to `DrawOp::TexturedQuad`.
- **Gradients:** Use `Paint::linear_gradient` (compiled to `DrawOp::LinearGradient`).
- **Shadows:** Use 1-pass analytical `Paint::box_gradient` for `boxShadow` (compiled to `DrawOp::ShadowQuad`). Do NOT implement multi-pass shadow FBOs.
- **Style allowlist:** TV components emit `SceneOp`s strictly within the 34-key `StylePatch` allowlist enforced by `ui-scene-ir`.

### 4.2 Strict `[gpu/blur]` Ban on TV
The following tokens and techniques are **strictly forbidden** on TV (enforced by CI lint and `ui-scene-ir` runtime rejection):
- `backdrop-filter`
- `backdropFilter`
- `filter: blur`
- `blur(`
- Multi-pass blur framebuffers (FBOs)

| Package | `[gpu/blur]` Policy |
|---|---|
| `ui-scene-ir` | **FORBIDDEN** (hard-fail compilation) |
| `ui-react-host` | **FORBIDDEN** |
| `ui-kit-tv` | **FORBIDDEN** |
| `ui-screen-tv` | **FORBIDDEN** |
| `ui-simulator` | **FORBIDDEN** |
| `ui-remote-pwa` | **ALLOWED** (sole exemption; mobile browser DOM) |

---

## 5. Canonical 6-Variant `UiFrame` / `DrawOp` Parity

`ui-simulator`, `display-sim`, and `display-hdmi` MUST render the exact same canonical 6-variant `DrawOp` stream emitted by `ui-scene-ir`:

1. `Rect`
2. `LinearGradient`
3. `ShadowQuad`
4. `TexturedQuad { key: TextureKey, src_uv, dst, tint }` (handles both `TextureKey::Asset { id, variant }` and `Alpha8` `TextureKey::GlyphAtlas(u32)`)
5. `PushClip`
6. `PopClip`

### 5.1 Parity Rules
- `ui-simulator` mounts `ui-screen-tv` directly and renders `UiFrame` (`DrawOp[]`) on Canvas2D/WebGL2 with the identical bundled `DejaVuSans` font and keyboard D-pad harness.
- `display-sim` renders the identical `UiFrame` stream on PC desktop or headless Mesa `llvmpipe`.
- `display-hdmi` renders the identical `UiFrame` stream on Raspberry Pi 3B+ VideoCore IV over `hal-drm-egl`.
- CI gate `ct-screen-os-assets` renders all 6 canonical screens (`Home`, `Channels`, `Movies`, `Detail`, `Settings`, `PlayerOsd`) at `1280x720` from recorded `UiFrame` fixtures and requires:
  - `SSIM >= 0.985`
  - Differing pixel ratio `<= 1.5%`
- On `SurfaceError::ContextReset { new_epoch }`, `ui-screen-tv` re-uploads active `Alpha8` glyph atlas pages and warm L1 `AssetPixelReadPort` textures, then re-submits the current `UiFrame` with `surface_epoch = new_epoch`.
