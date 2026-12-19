# TV OS Design System Contract (Hybrid A+C)

This document locks the visual, spatial, and interaction contract for all five UI streams in `tvos-client`. Every screen and component must follow this contract to maintain visual coherence and `< 16 ms` D-pad responsiveness on a Raspberry Pi 3B+ (`1080p`, `1 GB` RAM).

---

## 1. Visual Direction Split (Hybrid A + C)

The system uses two complementary dark palettes from `@tvos/ui-kit/tokens` so cinema browsing stays atmospheric while utility views stay scannable.

| Surface Group | Visual Mode | Primary Screens | Canvas & Surface Tokens | Active / Focus Accent |
| :--- | :--- | :--- | :--- | :--- |
| **Cinema & Launcher** | **Option A** (Apple TV / Infuse Ultra-Minimal) | Home Launcher, SWEET.TV VOD (Movies, Series, Shows, Continue, Favourites, Search), YouTube | `canvas` (`#0B0D11`), `surface` (`#161B24`), `scrimTop` / `scrimBottom` | Crisp white focus halo (`focusRing` `#FFFFFF` + subtle `focusGlow` + scale); no neon fills |
| **Utility & Remote** | **Option C** (Google TV Minimal) | SWEET.TV Live Channels & Split EPG/Archive, 2-Column Settings, Phone Remote PWA | `canvasAlt` (`#0E1117`), `surface` (`#161B24`), `surfaceHover` (`#1F2633`) | Soft tonal pills, muted ice-blue (`#A8C7FA` / `#E8F0FE`) progress and active state |

---

## 2. Core Layout & Token Rules

1. **Zero Nested Borders:** Never place a bordered card inside a bordered panel. Separate hierarchy using surface tone shifts (`canvas` → `surface` → `surfaceHover`), negative space, and scrims. Reserve borders strictly for the active focus halo (`FocusFrame` / `buildFocusHaloStyle`).
2. **Safe Area & Typography (`1920x1080`):** Respect `SAFE_MARGIN_H` (`64 px`) and `SAFE_MARGIN_V` (`48 px`) on all interactive controls. Use `@tvos/ui-kit` `TYPOGRAPHY` roles (`heroTitle`, `sectionTitle`, `cardTitle`, `rail`, `chip`, `body`, `meta`) for 10-foot legibility.
3. **Collapsible Icon Rail (`NavigationRail`):**
   - When content is focused (`collapsed={true}`), render a flush, borderless `80 px` icon-only strip on the left edge.
   - When the rail is focused (`collapsed={false}`), expand smoothly to `260 px` to reveal section labels and badges.
4. **Full-Bleed Hero (`HeroBanner`):**
   - Render edge-to-edge backdrop artwork under a smooth dark readability scrim (`scrimTop` / `scrimBottom`) with title, metadata, badges, and primary action.
   - Suppress `<Image>` mounting and decoding whenever `settling={true}`.
5. **Media Grids (`PosterCard` & `VideoCard`):**
   - **VOD Cinema (`VodCinemaTemplate`):** Render a spacious 5-column `2:3` `PosterCard` grid with translucent `FilterChipBar` chips and defensive `scrollRow` clamping.
   - **Video Streams (`VideoStreamsTemplate`):** Render a spacious `16:9` `VideoCard` grid with duration/live badges, creator metadata, and defensive `scrollRow` clamping.
6. **Settle-to-Render Skeletons (`SkeletonHero`, `SkeletonGrid`, `SkeletonCard`):**
   - During rapid rail or category/chip traversal (`NAV_SETTLE_DEBOUNCE_MS = 280`), move the focus highlight at `0 ms` and immediately render lightweight skeleton placeholders (`skeletonBase` / `skeletonShimmer`) with **zero `<Image>` mounts**.
   - Render empty-state copy ("Пока пусто" / empty message) ONLY when `!settling && !loading && items.length === 0`.
   - Commit immediately (`0 ms`) on `OK`/`Enter` or when moving focus directly into the grid (`Right` from rail / `Down` from chips).

---

## 3. Screen-Specific Contracts

### 3.1 Home Launcher (Stream 1 — Option A)
- Display real app icon tiles (`AppTile`) on the `#0B0D11` canvas with generous negative space.
- Set `showLabelOnlyOnFocus={true}` (default): app tile labels appear **only** when that tile has focus.
- Keep Quick Resume and top status minimal without boxed container borders.

### 3.2 Split EPG / Live TV Archive (Stream 4 — Option C)
- Use `TvArchiveTemplate` in borderless split layout: collapsible `80 px` / `260 px` icon rail + left compact channel list (logo, title, thin `#A8C7FA` live progress bar) + right live preview and vertical EPG schedule / playable archive list.
- Clamp `scrollRow` defensively on every channel or category change.

### 3.3 2-Column Settings (Stream 1 — Option C)
- Use `SettingsSplitList`: left category rail + right scrollable detail/control pane.
- Render the 25+ language options as a clean vertical scrollable list inside the right pane (zero horizontal overflow).
- Remove "Web apps" clutter; present connected accounts (SWEET.TV, YouTube) cleanly with status rows and direct sign-in actions.

### 3.4 Phone Remote PWA (Stream 2 — Option C)
- Use Material-dark surfaces (`#0E1117` / `#161B24`) and `#A8C7FA` active accents via `CSS_COLORS`.
- Provide a large thumb-friendly touchpad and D-pad area on the Remote tab.
- Use a **2-row compact channel/app bar** for fast switching without vertical clutter.

---

## 4. Forbidden Anti-Patterns

All code reviews and verification passes must reject:

1. **Nested panel borders:** Box-in-box `borderWidth: 1` frames around rails, headers, or card groups.
2. **Neon cyan pill spam:** Bright saturated cyan fills on unfocused buttons, chips, or badges.
3. **Unfocused Home tile text clutter:** Showing permanent text labels below unfocused `AppTile` icons on Home.
4. **Blocking image decode during fast traversal:** Mounting `<Image>` nodes for intermediate sections or filter chips before the `280 ms` settle window completes.
5. **Unclamped `scrollRow` slicing:** Slicing `items` past `items.length` after switching to a shorter list.
6. **Provider leakage in `@tvos/ui-kit` or `@tvos/reconciler`:** Referencing `sweet`, `sweettv`, `youtube`, `ytkeys`, `hdrezka`, or `kodi` inside shared packages.
