# Engineering Lessons from `media-stick` Git History

This report records 15 hardware and integration fixes from `c:\Users\hanzh\IdeaProjects\media-stick`.
Each entry maps a real failure on the Raspberry Pi 3B+ to its safeguard in `tvos-core`.

---

## 1. Playback and DVR Safeguards

### 1.1 `797b21b` — Parse top-level `url` and `link_type` in `MovieService/GetLink`

- **Commit:** `797b21b` — *kodi: parse top-level url and link_type in SWEET.TV MovieService/GetLink (#126)*
- **Live Hardware Failure:** Live VOD playback failed immediately after `GetLink` returned HTTP 200 OK.
- **Root Cause:** The legacy parser read only `http_stream.url` and `scheme`. Live SWEET.TV responses returned top-level `url` and `link_type` (`"HLS"` or `"DASH"`).
- **Safeguard Implemented:** `mediastick_sweetapi.vod_link`, `mediastick_sweetplay._extract_stream_candidates`, and `_format_drm` inspect top-level `url` and `link_type` before `http_stream`. The parser also normalizes `thumbnails` (`cols`, `playlist_url`).
- **Target `tvos-core` Mapping:**
  - `tvos-player`: `parse_get_link_response` checks top-level `url` and `link_type` before nested `http_stream`.
  - `tvos-services` (`sweettv.rs`): uncached `GetLink` resolution parses `url` and `link_type` without saving stream URLs to SQLite.

### 1.2 `5ac3f72` — Prevent stall watchdog from killing initial DVR buffer

- **Commit:** `5ac3f72` — *kodi: prevent stall watchdog from killing initial DVR buffer and wiping active session (#87)*
- **Live Hardware Failure:** The watchdog aborted DVR and VOD streams during startup buffering or right after an initial resume seek.
- **Root Cause:** The watchdog started counting stall time before audio and video rendered, and wiped the session on `give_up`.
- **Safeguard Implemented:** `SweetPlayerController` adds `STARTUP_GRACE = 30.0`, `SEEK_GRACE = 15.0`, and `INITIAL_SEEK_SETTLE = 2.0`. The watchdog waits for `_av_started` and `_initial_seek_done` (or 30 s grace) and keeps the session alive when exhausted.
- **Target `tvos-core` Mapping:**
  - `tvos-player`: `WatchdogState` (`STARTUP_GRACE_MS = 30000`, `SEEK_GRACE_MS = 15000`, 8 s stall timeout, 6 s cooldown, 3 CDN rotations, 30 s healthy reset) and `SweetPlayerController`.

### 1.3 `973f636` — Pre-select HLS variant for finished DVR archives and tune cache

- **Commit:** `973f636` — *device: pre-select HLS variant for finished DVR archives and tune Kodi 21 cache/image settings (#90) (#99)*
- **Live Hardware Failure:** Finished DVR archives bypassed `max_resolution` caps under `ffmpeg` and triggered Pi 3B+ RAM exhaustion from unscaled artwork.
- **Root Cause:** `ffmpeg` opened the HLS master playlist directly and picked the highest bitrate, including 4K streams. Uncapped poster textures filled the 1 GB system RAM.
- **Safeguard Implemented:** `mediastick_sweetplay` adds `is_finished_hls_archive`, `parse_hls_master`, `pick_hls_variant`, and `resolve_hls_variant`. It selects a single variant within `quality` (`720p` or `1080p`) when no external audio group exists. Kodi tuning sets `filecache.memorysize=32`, `filecache.readfactor=400`, and `imageres=540`.
- **Target `tvos-core` Mapping:**
  - `tvos-player`: `parse_hls_master`, `select_hls_variant`, and `libmpv` options (`demuxer-max-bytes`, `cache=yes`, `cache-secs=15`, `AbrCap::P720` at `speed > 1.25`).
  - `tvos-store`: `RamStore` enforces a 45 MB total cap and stores compressed WebP assets instead of raw RGBA textures.

### 1.4 `7d01647` — Route older finished HLS archives through `ffmpeg` when EPG window expired

- **Commit:** `7d01647` — *kodi: route older finished HLS archives through ffmpeg when EPG window expired (#49)*
- **Live Hardware Failure:** Older archive programmes hung or failed to seek when their EPG window dropped out of the live guide payload.
- **Root Cause:** `_ms_use_ffmpeg` required both `begin` and `end` metadata to match a positive timestamp before routing through `ffmpeg`. Missing `end` timestamps routed finished HLS archives to `inputstream.adaptive` as live streams.
- **Safeguard Implemented:** `_ms_use_ffmpeg` checks `(not end) or end <= int(time.time())`. Finished or window-expired HLS archives route reliably through the native demuxer.
- **Target `tvos-core` Mapping:**
  - `tvos-player`: `SweetPlayerController` and `select_hls_variant` handle finished archives independently of active EPG windows.
  - `tvos-protocol` (`timeline.rs`): `TimelineWindow` and `PlaybackMode::Archive` keep seek bounds valid without an active guide slice.

### 1.5 `85d4d14` — Resident player, `SeekCoalescer`, wall-clock timeline, and CDN failover

- **Commit:** `85d4d14` — *device: add resident SweetPlayerController, wall-clock timeline, CDN failover, and sprite parser (#67)*
- **Live Hardware Failure:** Rapid D-pad seeks starved HTTP connections, and live-edge playback oscillated between Live and Archive badges.
- **Root Cause:** Each remote click issued an immediate network seek. Client and server clocks drifted near the live edge without hysteresis.
- **Safeguard Implemented:** `SeekCoalescer` batches steps within a 0.6 s window using TV (`-15/-60`, `+60/+180/+300`) and VOD (`-10`, `+30`) step tables. `wall_timeline` snaps archive playback to live near the live edge and rotates up to 3 CDN mirrors.
- **Target `tvos-core` Mapping:**
  - `tvos-player`: `SeekCoalescer` (`COALESCE_WINDOW_MS = 600`), `WatchdogState`, and `SweetPlayerController`.
  - `tvos-protocol` (`timeline.rs`): `compute_live_edge_ms`, `compute_interpolated_position_ms`, and `resolve_timeline_state` (`LIVE_EDGE_SNAP_THRESHOLD_MS = 1500`, `LIVE_ARCHIVE_HYSTERESIS_MS = 3000`).

---

## 2. SWEET.TV API and ACL Safeguards

### 2.1 `55300ed` — Prefer clean hero banners, cap unreleased VOD episodes, and enrich EPG art

- **Commit:** `55300ed` — *device: prefer clean hero banners, cap unreleased VOD episodes, and batch-enrich EPG art (#80)*
- **Live Hardware Failure:** Series detail screens showed dozens of unplayable future episodes, and hero banners displayed text-heavy vertical posters.
- **Root Cause:** The SWEET.TV API returned future episodes with `duration = 0` inside `seasons`. Banner selection preferred `horizontal_poster_url` over clean `banner_url`.
- **Safeguard Implemented:** `filter_season_episodes` gates playable episodes on `duration > 0` and caps unreleased rows to one `coming_soon` stub with `release_date`. `_movie_card` prioritizes `banner_url` and `original_banner_url` for hero art. `enrich_epg_records` batch-fetches missing artwork via `GetEpgRecords.json`.
- **Target `tvos-core` Mapping:**
  - `tvos-services` (`sweettv.rs`): enforces the `duration > 0` released episode gate (ignoring `playable_episode_ids`) and clean `banner_url` priority.
  - `tvos-protocol` (`types.rs`): `VodEpisode.coming_soon`.
  - `tvos-store`: `SweetStore` stores `coming_soon` / `release_date` columns in `episodes` and resolves missing programme art.

### 2.2 `0a41ecc` — Rebuild `SweetStore` as canonical SQLite ACL and retire `api_cache`

- **Commit:** `0a41ecc` — *device: rebuild SweetStore as canonical SQLite ACL, wire API/resume ingest, and retire api_cache (#66)*
- **Live Hardware Failure:** Raw API JSON blobs leaked large payloads into cache tables, mixed second/millisecond timestamps, and risked persisting tokens or stream URLs.
- **Root Cause:** Generic `api_cache` stored unnormalized upstream responses without schema validation or secret checks. Sign-out left stale catalog rows on disk.
- **Safeguard Implemented:** `SweetStore` replaces `api_cache` with typed WAL tables (`meta`, `channel_categories`, `channels`, `programmes`, `titles`, `episodes`, `collections`, `search_index`, `swr_cache`). It normalizes 64-bit IDs and timestamps, strips title prefixes (`Прем'єра`, `Х/ф`, `Т/с`), enforces `SecretRefused`, and runs `clear()` on sign-out.
- **Target `tvos-core` Mapping:**
  - `tvos-store`: `SweetStore` SQLite WAL ACL implements all nine tables, prefix stripping, `can_archive` calculation, atomic `clear()`, and `SecretRefused` checks forbidding `GetLink` URL persistence.
  - `tvos-protocol` (`secrets.rs`): `SecretRefused` and `guard_no_secrets`.

---

## 3. TV UI and Focus Safeguards

### 3.1 `1fbcf19` — Replace fixed toggle buttons with scrollable filter list, 9-tab taxonomy, and debounce

- **Commit:** `1fbcf19` — *sweettv: horizontal filter list 409, 9-tab taxonomy, debounce and menu key (#103) (#107)*
- **Live Hardware Failure:** Extra genre chips truncated past slot 8, fast horizontal scrolling fired redundant API requests, and the remote Menu key failed to open the rail.
- **Root Cause:** The skin hard-coded eight `togglebutton` controls (`401..408`) and triggered catalog reloads immediately on focus movement.
- **Safeguard Implemented:** Control `409` uses a scrollable horizontal `list` supporting up to 18 genre chips and a 9-tab channel taxonomy. `Shelf` debounces chip focus changes with `CHIP_LOCAL_DELAY` / `CHIP_REMOTE_DELAY` and cancels pending timers on section switch. Pressing `Menu` moves focus to the left rail (`MENU`).
- **Target `tvos-core` Mapping:**
  - `tvos-services` (`sweettv.rs`, `sweettv_channel_tabs`): implements the 9-tab channel taxonomy (`main`, `g:cinema`, `g:knowledge`, `g:kids`, `g:sport`, `g:news`, `g:music`, `fast`, `all`) and SD-twin deduplication.
  - `tvos-protocol` (`types.rs`): `NavigationKey::Menu`.
  - `tvos-scene`: drives declarative `<View>` focus state via QuickJS and `Taffy` without hard-coded button slots.

### 3.2 `4e2bbd1` — Append pagination in place, guard empty-show focus, and strip `/cdn-cgi/image/`

- **Commit:** `4e2bbd1` — *kodi: fix sweettv pagination append, startup warm, empty-show focus, and hero art (#113)*
- **Live Hardware Failure:** Scrolling past page 1 reset the grid focus to item 0, empty shows trapped focus on an empty episode list, and hero images used low-resolution proxy URLs.
- **Root Cause:** Pagination called `ctrl.reset()`, `ondown` moved focus to `Container(410)` with zero items, and Cloudflare `/cdn-cgi/image/.../` URLs served downscaled art.
- **Safeguard Implemented:** `_append_cards` appends only new items to the grid. `_apply_show_detail` checks `has_episodes` and redirects focus to `BTN_FAV` when zero episodes exist. `strip_cdn_cgi` strips `/cdn-cgi/image/.../` prefixes so high-resolution artwork loads.
- **Target `tvos-core` Mapping:**
  - `tvos-store`: `RamStore::put_image` strips `/cdn-cgi/image/.../` prefixes during URL normalization.
  - `tvos-protocol` (`types.rs`): `CoreEvent::CatalogSlice` (`offset`, `total`) supports incremental pagination.
  - `tvos-services` (`sweettv.rs`): tracks pagination offsets and empty season guards.

### 3.3 `90bd02a` & `da5376c` — Publish structured `ui-context` and clear stale state on Home

- **Commits:** `90bd02a` — *kodi: publish youtube ui-context, handle ui_cmd, and clear stale context on home (#109) (#112)*; `da5376c` — *kodi: publish sweettv ui-context and handle ui_cmd (#111) (#115)*
- **Live Hardware Failure:** After exiting YouTube or SWEET.TV to the Home screen, the Phone Remote continued showing the previous app's Touch Bar chips and search bar.
- **Root Cause:** Only app windows wrote `/run/media-stick/ui-context.json`. Returning to Home never cleared the file.
- **Safeguard Implemented:** `service.py` calls `_clear_ui_context()` on `home_shown` notifications and whenever Kodi rests on Home (`HOME_WINDOWS`) without active video. Both YouTube and SWEET.TV publish validated `ui-context` snapshots and accept `ui_cmd` events.
- **Target `tvos-core` Mapping:**
  - `tvos-protocol` (`types.rs`): replaces file-based `ui-context` polling with typed `CoreEvent::SystemState`, `CoreEvent::CatalogSlice`, `ClientCommand::LoadCatalog`, and `NavigationKey::Home`.
  - `tvos-server`: broadcasts authoritative state snapshots over `/ws` whenever the shell transitions back to `CastOwner::Shell` or idle mode.

---

## 4. Phone Remote PWA and WebSocket Safeguards

### 4.1 `fd30599` — Prevent service worker from freezing stale HTTP-cached `/static/*.js`

- **Commit:** `fd30599` — *device: prevent sw.js from freezing stale HTTP-cached /static/*.js (#119)*
- **Live Hardware Failure:** Phones kept executing old ES modules after a Pi deploy even when `sw.js` updated its `CACHE_NAME`.
- **Root Cause:** `sw.js` served `/static/*.js` cache-first and used default browser HTTP cache during `install`, locking stale JS inside Cache Storage.
- **Safeguard Implemented:** `sw.js` fetches unversioned `/static/` assets with `{ cache: 'no-cache' }` network-first (falling back to cache offline) and pre-caches assets with `{ cache: 'reload' }`.
- **Target `tvos-core` Mapping:**
  - `tvos-server`: `Router::fallback_service` (`ServeDir` for `apps/phone-remote/dist`) sets `Cache-Control: no-cache` on `sw.js`, `.js`, and `.css` responses.

### 4.2 `aacae9c` — Mask iOS standalone PWA status bar safe-area and stack tabs

- **Commit:** `aacae9c` — *device: mask iOS standalone PWA status bar safe-area and stack tabs (#121) (#124)*
- **Live Hardware Failure:** On iPhone standalone PWAs, scrolled remote content bled behind the translucent notch status bar and overlapped the bottom tab bar.
- **Root Cause:** `body` lacked an opaque top safe-area mask, and `.tabs` lacked a `z-index` above scrolled panels.
- **Safeguard Implemented:** `body::before` renders a fixed opaque mask sized to `env(safe-area-inset-top)` (hidden in fullscreen mode `body.fs`), and `.tabs` receives `z-index: 40`.
- **Target `tvos-core` Mapping:**
  - `tvos-server`: serves the built `apps/phone-remote/dist` PWA bundle directly with no HTML rewriting.
  - `tvos-protocol` (`binary.rs`): maintains `OPCODE_TOUCH_DELTA` (`0x01`) and `OPCODE_UI_PREVIEW_JPEG` (`0x02`) binary framing used by the Phone Remote viewport.

### 4.3 `fb88fee` — Bounded UI-context schema, secret guard, tmpfs watcher, and `WsHub` initial push

- **Commit:** `fb88fee` — *device: add Pure Core ui-context schema, tmpfs watcher, and WsHub on_open (#98)*
- **Live Hardware Failure:** New WebSocket clients waited silently for state until the next user action, and malformed context updates risked leaking sensitive tokens or exceeding buffer limits.
- **Root Cause:** `WsHub` lacked an `on_open` state push, and context writers lacked strict size and secret validation before truncation.
- **Safeguard Implemented:** `mediastick_ui_context` enforces `MAX_CONTEXT_BYTES = 8192`, recursively rejects secret keys and token patterns via `looks_secret` before truncation, and validates `ui_cmd` schemas. `WsHub` pushes the active snapshot immediately inside `on_open`, while `UiContextWatcher` polls only when `ws_count() > 0`.
- **Target `tvos-core` Mapping:**
  - `tvos-protocol` (`secrets.rs`): `contains_secret_pattern`, `is_sensitive_field_name`, `guard_no_secrets`, and `SecretRefused`.
  - `tvos-server`: WebSocket `/ws` pushes `WELCOME`, `SYSTEM_STATE`, `CAST_STATE`, `QUICK_RESUME_LIST`, `ONBOARDING_STATE`, and `EPG_SLICE` on client open.
  - `tvos-store`: `RamStore` keeps transient state in `/dev/shm` tmpfs under a 45 MB ceiling.

---

## 5. Cast, Display, Audio, and Boot Safeguards

### 5.1 `71b64db` — Add HDMI/3.5mm audio switcher, Kodi 21 preview cap, and boot speedup

- **Commit:** `71b64db` — *device: add HDMI/3.5mm audio switcher, Kodi 21 preview cap, and boot speedup (#122) (#125)*
- **Live Hardware Failure:** PipeWire defaulted to the wrong sink or muted 3.5 mm analog audio, Kodi 21 ignored legacy `max_resolution` caps on previews, and eager background warming slowed cold boot.
- **Root Cause:** WirePlumber lacked sink priority and ALSA headroom rules for `vc4-hdmi` vs `bcm2835` headphones, Kodi 21 `inputstream.adaptive` required `chooser_resolution_max`, and `prefetch.warm` competed with startup rendering.
- **Safeguard Implemented:** `mediastick_audio` and `51-media-stick-audio.conf` pin `vc4-hdmi` (priority 2000) above `bcm2835` headphones (priority 900, headroom 1024) and switch sinks via `wpctl`. `select_demuxer` sets `chooser_resolution_max` and `chooser_resolution_secure_max`. `prefetch.warm` waits `INITIAL_DELAY = 4.0` s before starting background fetches.
- **Target `tvos-core` Mapping:**
  - `tvos-arbiter`: `PipeWireController` and `AudioSwitchBackend` toggle `AudioOutput::Hdmi` and `AudioOutput::Headphones` at 48 kHz (`quantum=1024`) via `wpctl`.
  - `tvos-player`: enforces `AbrCap` (`720p` / `1080p` / `unlimited`) directly inside `select_hls_variant` and `libmpv` bitrate limits.
  - `tvos-store`: `catalog.zst` loads 300 channels and EPG in under 50 ms at cold start.

### 5.2 `cd9e777` — Wire AirPlay, Miracast, and web apps to `displayd` with audio-only pause

- **Commit:** `cd9e777` — *device: wire airplay/miracast/web-app to displayd, deduplicate drm splash, and add pipewire (#33)*
- **Live Hardware Failure:** Starting AirPlay audio killed the entire Kodi UI and video stack, while Miracast and AirPlay raced to stop each other's systemd units.
- **Root Cause:** Receivers managed `systemctl stop kodi.service` directly without a central display lock, and treated AirPlay audio-only connections identically to video mirroring.
- **Safeguard Implemented:** `airplay` pauses Kodi via JSON-RPC on `AUDIO_START` without seizing DRM display ownership, and acquires `CAST_AIRPLAY` from `mediastick-displayd` only for video mirroring. `miracast` acquires `CAST_MIRACAST`, pauses Wi-Fi P2P `p2p_listen` during active projection (`parse_p2p_event`), and releases ownership cleanly on teardown.
- **Target `tvos-core` Mapping:**
  - `tvos-arbiter`: `DisplayStateMachine` (implementing `tvos_protocol::DisplayArbitrator`) manages `Shell`, `Airplay`, `Miracast`, `Webapp`, and `Standby` transitions plus `is_p2p_allowed`.
  - `tvos-cast`: `CastReceiverManager` (implementing `tvos_protocol::CastBridge`) enforces mutual exclusion across `AirPlay`, `Miracast`, and `Moonlight` and distinguishes audio-only AirPlay from video mirroring.
  - `tvos-core`: executes `<= 50 ms` `QuickResumeCapsule` handoff on video cast takeover and instant `0 ms` shell restore on release.

---

## 6. Summary Mapping Table

| Commit | Domain | Safeguard Summary | `tvos-core` Crate & Symbol |
|---|---|---|---|
| `797b21b` | SWEET.TV API | Parse top-level `url` and `link_type` | `tvos-player::parse_get_link_response`, `tvos-services::sweettv` |
| `5ac3f72` | Playback / DVR | 30 s startup and 15 s seek grace | `tvos-player::WatchdogState`, `SweetPlayerController` |
| `973f636` | Playback / RAM | Pre-select HLS variant; cap texture RAM | `tvos-player::parse_hls_master`, `select_hls_variant`, `tvos-store::RamStore` |
| `7d01647` | Playback / DVR | Route expired-EPG archives natively | `tvos-player::SweetPlayerController`, `tvos-protocol::TimelineWindow` |
| `85d4d14` | Playback / DVR | 0.6 s seek coalescer; live-edge snap | `tvos-player::SeekCoalescer`, `tvos-protocol::resolve_timeline_state` |
| `55300ed` | SWEET.TV API | `duration > 0` gate; clean hero banners | `tvos-services::sweettv`, `tvos-store::SweetStore`, `VodEpisode` |
| `0a41ecc` | Store / Security | Canonical SQLite ACL; `SecretRefused` | `tvos-store::SweetStore`, `tvos-protocol::guard_no_secrets` |
| `1fbcf19` | TV UI / Focus | Scrollable chips, 9 tabs, debounce, `MENU` | `tvos-services::sweettv`, `NavigationKey::Menu`, `tvos-scene` |
| `4e2bbd1` | TV UI / Focus | In-place append, empty focus, strip proxy | `tvos-store::RamStore::put_image`, `CatalogSlice` |
| `90bd02a`/`da5376c` | TV UI / Context | Clear stale context on Home | `tvos-protocol::CoreEvent`, `tvos-server` WS state sync |
| `fd30599` | Phone Remote PWA | Network-first `/static/*.js` in `sw.js` | `tvos-server` (`ServeDir` `Cache-Control: no-cache`) |
| `aacae9c` | Phone Remote PWA | iOS notch mask and stacked tab z-index | `tvos-server` (static PWA host), `tvos-protocol::binary` |
| `fb88fee` | Store / WS | Secret scan pre-truncation; WS `on_open` | `tvos-protocol::secrets`, `tvos-server` `/ws`, `tvos-store::RamStore` |
| `71b64db` | Audio / Boot | PipeWire sink switcher; preview cap; fast boot | `tvos-arbiter::PipeWireController`, `tvos-store` (`catalog.zst`) |
| `cd9e777` | Cast / Display | Central display arbiter; audio-only AirPlay | `tvos-arbiter::DisplayStateMachine`, `tvos-cast::CastReceiverManager` |
