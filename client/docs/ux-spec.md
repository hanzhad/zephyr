# `tvos-client` R1 UI/UX & Feature Parity Specification

## 1. Scope and Non-Goals

This specification defines the TV Shell (`1920x1080`) and Phone Remote (`390x844`) user interfaces for `tvos-client`. Both clients deliver complete user-feature parity with `media-stick` over raw domain facts from `Core`.

- **Raw Domain Facts Only**: Core sends raw state (`PLAYER_STATE`, `EPG_SLICE`, `CATALOG_SLICE`, `SYSTEM_STATE`). Clients compute timeline formatting, `60 FPS` interpolation, program boundary lookups, and localization.
- **US Monetization Excluded**: Exclude FAST channels, ad insertion, US cable bundles, paywall upsells, and billing prompts.
- **DRM Video Protection**: Capture only the `UI plane` (`640x360` JPEG) for `0x02` screen preview frames. Render a `drmMasked` shield when protected video plays underneath.
- **Secret Isolation**: Keep API keys (`AIza...`), OAuth secrets (`GOCSPX-...`), and tokens out of `ONBOARDING_STATE`, protocol events, and logs.

---

## 2. TV Shell (`1920x1080`) Layout and Visual Rules

Design every TV screen for 10-foot viewing at `1920x1080` (`16:9`) using only `<View>`, `<Text>`, and `<Image>` primitives.

### 2.1. Grid, Safe Margins, and Focus Zones

- **Safe Margins**: Reserve `64px` horizontal and `48px` vertical outer margins (`1792x984` active canvas).
- **Focus Zone Budget**: Display at most `3` concurrent focus zones per screen (for example: `280px` Left Rail, `52px` Filter Chips, and `4x2` Card Grid or Hero).
- **Navigation Input**: Support full LRUD (`UP`, `DOWN`, `LEFT`, `RIGHT`, `OK`, `BACK`, `HOME`) and `0-9` numeric channel jump (`1.5s` auto-commit). Omit dense tables and mouse-only scrollbars.

### 2.2. Focus Animation and Color Tokens (`0xRRGGBBAA`)

- **Focused State**: Render a `3px` `#FFFFFF` (`0xFFFFFFFF`) border and `scale: 1.05` with `transitionMs: 140`.
- **Unfocused State**: Render cards at `scale: 1.0` and `opacity: 0.92` (`transitionMs: 140`).
- **Surface Tokens**: Background `0x0E1117FF` (`#0E1117`), Card `0x1A202CFF` (`#1A202C`), Elevated Pill `0x262F40FF` (`#262F40`).
- **Text Tokens**: Primary `0xF2F3F5FF`, Muted `0xA3A8B3FF`.
- **Brand Accents**: SWEET.TV Teal `0x00D2C6FF` (`#00D2C6`), Gold EPG/Live `0xFFC857FF` (`#FFC857`), YouTube Red `0xFF3D3DFF` (`#FF3D3D`).

### 2.3. Typography Scale and Overflow

- **Body & Meta**: Minimum `22px` font size (`fontWeight: 400`).
- **Card Title**: `26px` (`fontWeight: 600`).
- **Rail & Chip Labels**: `32px` (`fontWeight: 600`).
- **Hero Title**: `48px` (`fontWeight: 700`).
- **Overflow Rule**: Set `maxLines` (`1` or `2`) on every `<Text>` node so overflow clips cleanly with `…`.

### 2.4. System Mini-Player, Static Posters, and Speed Cap

- **System Mini-Player (`480x270`)**: Pin a persistent `480x270` live frame in the bottom-right corner across Home, SWEET.TV, and YouTube. Press `OK` to expand fullscreen, or press `Stop` to dismiss.
- **Single-Decoder Poster Rule**: Keep card hover previews as static posters while the `480x270` mini-player is active. Never allocate a second H.264 decoder.
- **High-Speed ABR Cap**: Automatically set `abrCap: '720p'` whenever playback `speed > 1.25` (`1.5x` or `2x`).
- **Live-Edge Transition**: When `'archive'` playback reaches `liveEdgeMs`, transition `mode` to `'live'` and reset `speed` to `1`.

---

## 3. Phone Remote (`390x844` Mobile PWA) Ergonomics

Preserve and improve the reference layout from `media_1795817050689_a6659e63.png`. Target a `390x844` mobile viewport with `env(safe-area-inset-*)` padding and `>= 44px` touch targets.

### 3.1. Surface and Color Tokens

- **Surfaces**: Background `#121620`, Sheet/Card `#1F2633`, Secondary Pill `#2A3344`.
- **Accents**: Primary Teal `#00D2C6`, Live/EPG Tick Gold `#FFC857`.
- **Text**: Primary `#FFFFFF`, Muted `rgba(255,255,255,0.68)`.

### 3.2. Header and Compact Now-Playing Bar

- **Top Bar**: Place `Media Stick` (`20px` bold) on the left. Place a Status Pill (`8px` green/amber/red dot + truncated `"Playing: ..."`) on the right.
- **Compact Now-Playing Bar**: Render a `64px` high card (`18px` radius) above the bottom tab bar across all tabs. Include a `72x44` thumbnail, 1-line title, `3px` progress track, and `44px` circular Play/Pause button. Tap anywhere on the bar to open the Now-Playing Drawer.

### 3.3. Now-Playing Drawer Hierarchy

Order controls vertically from top to bottom without overlap:

1. **Header & Metadata**: Render a `44x5px` drag handle, 2-line centered title (`20px` bold), and 1 centered metadata line (`Title · Channel · HH:MM · lag · Source`).
2. **Timeline Scrubber**: Show `start` (left), `current · lag` or cyan `Fine scrub ×10` (center), and `end` (right). Render a white progress bar, `18px` thumb knob, gold `#FFC857` EPG boundary ticks, and live-edge marker. Display `"Next at HH:MM: Title"` below the rail. Drag horizontally to seek, or pull vertically (`|dy| > 36px`) for `10x` fine scrub.
3. **5-Button Transport Cluster**: Render `-15s` | `⏮ Prev` | `68px` white circular `Play/Pause` | `Next ⏭` | `+1m`. Switch `-15s` / `+1m` to `-10s` / `+30s` for VOD and YouTube. Coalesce rapid taps over `0.6s` and show an accumulated delta badge (such as `−45s`) before sending `SEEK_TO`.
4. **Quick Jumps & Speed Row**: Render `↺ From start` | `+3m` | `● Live` (high-contrast white pill when lagging live). Below that row, render segmented Speed pills (`1x`, `1.25x`, `1.5x`, `2x`), disabled when `!seekable`.
5. **Volume Cluster**: Render `Vol-` (`44px`), horizontal slider, `Vol+` (`44px`), and Mute toggle.
6. **Action Pills**: Render a 2-column row (`Player menu` | `Info`), a full-width `Stop` pill, and a full-width `Close` pill.

### 3.4. Navigation Tabs (`Watch`, `Remote`, `Settings`)

- **`Watch` Tab**: Show Quick Resume capsules, app launcher tiles, SWEET.TV 6-section browse, and YouTube browse/search. Provide **Local-First IndexedDB EPG Search** (`tvos_epg_v1`) with an in-memory index returning channel and program matches in `< 5 ms` plus a query timing badge.
- **`Remote` Tab**: Provide top corner toggles (`Preview` | `D-pad` / `Touchpad`). Render a circular SVG D-pad with `OK`, or switch to the Touchpad sending `0x01` `TOUCH_DELTA` frames (inertia, tap=`OK`, hold=`Back`/Context, 2-finger scroll, sensitivity slider). Include quick keys (`Back`, `Home`, `Menu`, `Keyboard`, `Search`) and a Volume row. Expand `Preview` to open the **Live UI Preview Drawer (`0x02`)** displaying `640x360` JPEG frames (`10/15 FPS`) with tap/swipe forwarding and a `drmMasked` shield over protected video.
- **`Settings` Tab**: Provide Cast & Web Apps (`AirPlay`, `Miracast`, `Web Apps`, `Return to Shell`), Onboarding & Accounts (`Sign-in`, `YouTube Keys` 4-step wizard with local `AIza` / `GOCSPX` validation), HDMI-CEC (`TV Standby`, `TV Wake`), Language (`ru`/`uk`/`en`), Audio (`HDMI`/`3.5mm`), Quality Cap (`720p`/`1080p`/`unlimited`), Local EPG Index status, and Demo Fault Injector.

---

## 4. Complete R1 Feature Parity Matrix

| `media-stick` Feature | TV Shell (`1920x1080`) | Phone Remote (`390x844`) | Protocol / Core Fact |
|---|---|---|---|
| **Home Launcher** | Wallpaper backdrop, top-right IP/Net pill + clock, MRU bottom app row + Phone QR, left drawer (`Search`, `Accounts`, `Phone & Network`, `Settings`, `Power`), 30s idle dim | Header status pill (`Playing`/`Paused`/`Idle`), `Watch` app launcher grid | `SYSTEM_STATE`, `QUICK_RESUME_LIST`, `KEY_INPUT` |
| **SWEET.TV Live + EPG** | 7-section left rail (`Search`, `Continue`, `Favourites`, `Shows`, `Series`, `Movies`, `TV Channels`), Hero banner, filter chips, 4x2 grid / wide channel cards with live progress, `0-9` digit jump | `Watch > SWEET.TV`: 6 section pills, sticky search, `< 5 ms` IndexedDB EPG search, channel list, 7-day Channel Guide sheet | `ChannelSummary`, `EpgProgram`, `SUBSCRIBE_EPG`, `EPG_SLICE`, `PLAY_CHANNEL` |
| **SWEET.TV DVR Archive** | 7-day Channel Guide modal (`Yesterday`, `Today`, `Tomorrow`, dates), archive playability badges, `From start` Hero CTA, live-edge handoff | Now-Playing drawer (`-15s`/`Prev`/`Play-Pause`/`Next`/`+1m`, `From start`/`+3m`/`Live`, gold EPG ticks, `×10` vertical scrub, `0.6s` tap coalescing) | `mode: 'live' \| 'archive'`, `SEEK_TO`, `TimelineWindow`, `speed` auto-reset at `maxSeekMs` |
| **SWEET.TV VOD, Shows, Continue, Favourites** | Movie Detail modal, Series/Shows modal with Season tabs & `Next Up` CTA, local `Continue` and `Favourites` sections | VOD/Show detail sheets, season pills, local favourite toggle (`ch:`, `vod:`, `show:`), Continue cards | `CATALOG_SLICE`, `PLAY_CONTENT`, `TOGGLE_FAVOURITE`, `SYSTEM_STATE.resumePositions` |
| **YouTube** | 7-section rail (`Recommendations`, `Subscriptions`, `Watch later`, `History`, `Playlists`, `Trending`, `Search`), profile avatar badge, 4-col grid, folder drill-down, auto-pagination, `NeedKey`/`SignIn`/`NoChannel`/`Empty`/`Error` cards | `Watch > YouTube`: section chips, search bar + kind filter, folder navigation, Play-on-TV sheet (`Resume` / `From start`) | `LOAD_CATALOG`, `PLAY_CONTENT` (`source: 'youtube'`), `ONBOARDING_STATE` |
| **System Mini-Player (PiP)** | Persistent `480x270` bottom-right frame across Home, SWEET.TV, and YouTube; `OK` expands fullscreen; `Stop` dismisses; static posters while active | `64px` Compact Now-Playing bar visible across all tabs; tap opens full player drawer | Active `PlayerSnapshot` while shell navigates away from fullscreen |
| **Quick Resume** | Reopening SWEET.TV or YouTube restores last `section`, `filter`, `focusKey`, `scrollIndex`, `navStack`, and stopped `mediaRef` | Quick Resume capsules in `Watch` home for 1-tap restore on TV | `QUICK_RESUME_LIST`, `SAVE_QUICK_RESUME` |
| **AirPlay / Miracast / Web Apps** | Cast / Web-App status overlay (`AirPlay` PIN & audio cover, `Miracast` Win+K, `Web App` HUD) with `Return to Shell` CTA | Top Cast Banner (`Now on screen` + `Return to TV`) and Cast controls in `Settings` | `CAST_STATE`, `CAST_CONTROL` |
| **Phone Remote Trackpad & Preview** | Handles virtual pointer/tap/scroll events and captures `640x360` UI plane | D-pad <-> Touchpad (`0x01` 6-byte LE with inertia, tap=`OK`, hold=`Back`, 2-finger scroll) + UI Preview Drawer (`0x02` `10/15 FPS` + `drmMasked` shield) | `0x01` `TOUCH_DELTA`, `0x02` `UI_PREVIEW_JPEG`, `SET_PREVIEW_STREAM` |
| **Onboarding** | Centered card: QR + code + 3-step recipe (`signin`), or 4-step Google Key checklist with `done`/`now`/`todo` chips (`keys`) | `#ob-sheet` drawer (minimizable pill, copy code, deep-link, `Cancel` / `Renew code`, 4-step Key Wizard validating `AIza` / `GOCSPX` locally) | `ONBOARDING_STATE`, `ONBOARDING_ACTION` |
| **HDMI-CEC & Device Settings** | Home Power/CEC menu (`Standby`, `Wake`, `Restart`) + Settings (`ru`/`uk`/`en`, `HDMI`/`3.5mm`, `720p`/`1080p`/`unlimited`) | `Settings` tab: `TV Standby` / `TV Wake`, Language, Audio Output, Quality Cap, EPG Index status, Demo Fault Injector | `CEC_CONTROL`, `SET_SYSTEM_PREF`, `SYSTEM_STATE` |

---

## 5. Localization (`ru`, `uk`, `en`), Character Budgets, and Zero-Clipping Rules

- **Supported Locales**: Define `LocaleCode = 'ru' | 'uk' | 'en'` with `'ru'` as the default locale.
- **Key Taxonomy**: Organize all dictionary keys under `common.*`, `home.*`, `player.*`, `sweettv.*`, `youtube.*`, `remote.*`, `cast.*`, `cec.*`, `onboarding.*`, `settings.*`, and `errors.*`.
- **Slavic Pluralization**: Port `ru` and `uk` translations and pipe-delimited `one|few|many` plural forms from `sweettv_text.py` and `panel` UI. Use `one|other` for `en`.
- **Character Budgets**:
  - Keep chip, tab, and action button labels `<= 28` characters across `ru`, `uk`, and `en`.
  - Keep secondary labels and metadata subtitles `<= 64` characters.
- **Zero-Clipping Enforcement**:
  - Declare `maxLines` (`1` or `2`) on every TV `<Text>` element so text truncates cleanly with `…`.
  - Style Phone Remote buttons with `min-height: 44px`, `overflow: hidden`, and `text-overflow: ellipsis` or clean 2-line wrap.
  - Run automated tests verifying 100% key parity, non-empty strings, and matching interpolation placeholders across `ru`, `uk`, and `en`.

---

## 6. Lessons and Edge-Case Logic from `media-stick` History

These rules implement fixes from `media-stick` inside `apps/tv-shell`, `apps/phone-remote`, and `apps/simulator` without changing protocol contracts.

### 6.1. SWEET.TV Channel Taxonomy, Chips, Menu Toggle, and Empty Focus

- **9-Tab Channel Taxonomy**: Group channels into `Main`, `Movies & Series`, `Knowledge`, `Kids`, `Sport`, `News`, `Music`, `24/7`, and `All` (`ru`/`uk`/`en`). Hide an SD twin when a matching `<name> HD` channel exists. Hide `4K` and `UHD` channels unless `qualityCap === 'unlimited'`.
- **Horizontal Chip Debounce**: Debounce local chip changes (`channels`, `shows`) by `120 ms` and remote catalog chip changes (`movies`, `series`) by `280 ms`. Flush the pending chip immediately on `DOWN`, and cancel it when moving `UP` or `LEFT`.
- **`MENU` Key Rail Toggle**: Press `MENU` in SWEET.TV or YouTube to close any active modal. Toggle focus between the left rail and the main grid or search header.
- **Top-of-Page Scoped Search**: Place contextual search (`Search in {section}` vs global `Search everything`) above the grid so users filter the active section.
- **Empty-State Focus Fallback**: Block `DOWN` navigation from chips when `cards.length === 0`. Route focus to `MENU`, scoped search, `Favourite`, or the empty-state action button.

### 6.2. Episodes, `Next Up`, Unreleased Content, and Expired Archive

- **`comingSoon` ("Скоро") Cap**: Disable playback and show `Coming soon` for unreleased VOD titles (`released === false`). Collapse consecutive unreleased future episodes in series and shows into one capped `comingSoon` row that blocks playback.
- **`Next Up` Selector**: Pre-select the latest in-progress episode (`Resume S{s} E{e} from {time}`) or the next unwatched episode. Focus that season tab and episode row when the modal opens.
- **Dimmed Expired Archive Rows**: Dim past EPG rows outside `archiveHours` (`canArchive: false`) with `"Not in the archive"`, and mark future rows `"Soon"`. Block playback with a localized notice. Place initial guide focus on `live`, or on the first `canArchive` row.
- **DVR Watchdog Grace and VOD Fallback**: Enforce `30 s` startup grace and `15 s` seek grace before flagging stalls. Inspect top-level `url` and `link_type` before nested streams.

### 6.3. Hero Hover Preview, Artwork Priority, Focus Ring, and Pagination

- **1.0 s Live Hover Preview**: Start live preview after a `1.0 s` dwell on a channel card only when preview is enabled and the `480x270` mini-player is inactive. Stop preview immediately on section switch, modal open, search, or `0-9` jump.
- **`16:9` Banner vs `2:3` Poster Priority**: Resolve Hero backdrops in order: `program hero -> channel banner -> horizontal poster -> poster`. Use `2:3` portrait cards for `Movies` and `Series`. Use `16:9` wide cards with a color initial plate for `Channels`, `Continue`, and `Favourites`.
- **Concentric Active-Only Focus Ring**: Render focus borders outside rounded corners (`borderRadius + 4px`). Display the focus ring only while that list or grid holds active focus.
- **Pagination Append in Place**: Append incremental pages (`offset` and `hasMore`) deduplicated by `id` without resetting scroll position or jumping focus to `0`.

### 6.4. Phone Remote Touch Bar, PWA Safe-Area, Scrubber, and Context Sync

- **Icon-Compact Touch Bar & Corner Switchers**: Show section pill, scrollable chips, and `34px` icon-only sort/action buttons above the pad without duplicate search buttons. Use top corner pills (`Preview` | `D-pad` / `Touchpad`) to switch the center stage without shifting bottom key rows.
- **iOS Safe-Area Mask & Stacked Tabs**: Mask `env(safe-area-inset-top)` above scrolled lists and below fullscreen preview so content stays clear of the status bar. Stack bottom navigation tabs cleanly on narrow screens.
- **Network-First `sw.js`**: Fetch JS and CSS assets with `{ cache: 'no-cache' }` and use cache only when offline.
- **Fine-Scrubber, Smart-Seek, and `txId` Hold**:
  - Render `[minSeekMs, liveEdgeMs]` with `#FFC857` program boundary ticks.
  - Engage `Fine scrub ×10` (`#00D2C6`) when vertical drag exceeds `|dy| > 36px`, and commit the position from `80 ms` before pointer release.
  - Coalesce rapid `-15s`/`+1m`/`+3m` taps over `0.6 s` with a cumulative delta badge before sending `SEEK_TO`. Hold optimistic position until `lastAckTxId` confirms or `COMMAND_ERROR` reverts.
- **Clear Stale Context on Home Exit**: Clear active app `ui_context` immediately when returning Home or unmounting SWEET.TV or YouTube.
