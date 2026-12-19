# Caching, Networking, Warmup & Non-Blocking Input Architecture

This document defines the unified caching, networking, startup warmup, and input-handling contract for `tvos-core` and `tvos-client`. Both repositories must enforce these invariants to maintain zero-perceived-latency navigation and `< 16 ms` D-pad responsiveness on a Raspberry Pi 3B+ (`1 GB` RAM, 4-core ARMv7).

> **Pure Core Rule:** Pure core crates (`tvos-store`, `tvos-player`, `tvos-scene`, `tvos-arbiter`, `tvos-plugins`, `tvos-server`) must remain provider-agnostic. Provider-specific policies (TTLs, warmup targets, invalidation hooks) live in `apps/sweettv`, `apps/youtube`, and the composition root `crates/tvos-core`.

---

## 1. End-to-End Pipeline Architecture

```mermaid
flowchart LR
    subgraph Client["tvos-client (TV Shell / Phone Remote)"]
        Input["D-Pad / Touch Input"] -->|"immediate (<16ms)"| Focus["Local Focus Engine"]
        Focus -->|"settle 280ms / search 250ms"| ReqGen["Monotonic requestId\n& Client SWR Cache"]
        ReqGen -->|"WS Command"| Transport["WebSocket Transport"]
        Transport -->|"CATALOG_SLICE / EPG_SLICE / VOD_DETAIL"| Correlate["requestId & Tuple\nCorrelation"]
        Correlate -->|"anchor by item.id"| UI["UI State\n(Loading vs Empty)"]
    end

    subgraph Core["tvos-core (Rust Daemon)"]
        WS["WS / QuickJS Loops"] -->|"KEY_INPUT: sync fast-path"| Scene["scene_actor"]
        WS -->|"LOAD_* / SUBSCRIBE_EPG:\nspawn async task"| Dispatch["Non-Blocking\nCommand Dispatcher"]
        Dispatch --> SWR["SWR Cache Layer\n(RAM + SQLite WAL)"]
        SWR -->|"Fresh / Stale Hit\n(instant emit)"| Emit["emit_core_event\n(WS + scene_actor)"]
        SWR -->|"Stale or Miss"| Coalesce["Singleflight\nInflight Coalescer"]
        Coalesce -->|"Semaphore (max 3)"| Upstream["Upstream Provider APIs\n& /cache/img Proxy"]
        Upstream -->|"update cache +\npush fresh event"| Emit
    end

    Transport <--> WS
    Emit --> Transport
```

---

## 2. Zero-Perceived-Latency Networking

### 2.1 Stale-While-Revalidate (SWR) State Machine

Every cached dataset follows a strict three-state freshness lifecycle computed from `age = now_ms - fetched_at_ms`:

```mermaid
stateDiagram-v2
    [*] --> Miss
    Miss --> Fresh: Upstream fetch succeeds
    Fresh --> Stale: age >= fresh_ttl
    Stale --> Fresh: Background revalidation succeeds
    Stale --> HardExpired: age >= swr_window
    HardExpired --> Fresh: Foreground fetch succeeds
    Fresh --> Invalidated: User mutation / Pref change
    Stale --> Invalidated: User mutation / Pref change
    Invalidated --> Fresh: Immediate refresh
```

1. **Fresh (`age < fresh_ttl`):** Serve immediately from cache (`stale: false`, `revalidating: false`). Do not start a background fetch.
2. **Stale (`fresh_ttl <= age < swr_window`):** Serve immediately from cache (`stale: true`, `revalidating: true`). Trigger a silent background revalidation through the singleflight coalescer. When the background fetch completes, update RAM and SQLite stores and push an updated event (`stale: false`, `revalidating: false`) via `emit_core_event` so both WebSocket clients and the embedded QuickJS `scene_actor` receive it.
3. **Hard-Expired (`age >= swr_window`) or Miss:** Do not serve expired data as fresh. Emit or render a loading state on the client, fetch upstream through the singleflight coalescer, persist to cache, and emit the fresh response (`stale: false`, `revalidating: false`).
4. **Offline / Upstream Failure Fallback:** If a background revalidation fails, keep the last stale entry until `hard_stale_expiry` and clear `revalidating`. Never overwrite valid cached data with an upstream error payload.

### 2.2 Singleflight Inflight Coalescing

All upstream network operations must deduplicate concurrent requests for the same canonical key using a generic singleflight / inflight registry (e.g., `tokio::sync::broadcast` or `watch` / `Notify` keyed by canonical cache key):

- **Catalog sections** (`source`, `section`, `folder_id`, `filter`, `sort`, `query`, `locale`, `offset`, `limit`)
- **Provider configuration** (`locale`, e.g., genres, countries, excluded-genre IDs `[1, 3]`)
- **Channel list** (`locale`)
- **EPG day slices** (`channel_id`, `day_key`)
- **VOD detail** (`app_id`, `item_id`, `locale`)
- **Auth bearer token refresh** (`try_refresh_bearer` serialized behind an async `Mutex` / singleflight so concurrent `401` responses share one refresh call and never race on rotating `refresh_token`s)
- **Image proxy `/cache/img`** (keyed by normalized URL hash after stripping Cloudflare `/cdn-cgi/image/<params>/` prefixes)

When N callers request the same key concurrently, exactly 1 upstream request runs. All N callers await the shared result and receive it without duplicate HTTP calls or duplicate WebP transcodes.

### 2.3 Protocol Correlation & Freshness Metadata

All protocol extensions are optional fields (`Option<T>` with `#[serde(default, skip_serializing_if = "Option::is_none")]` in `tvos-protocol` and optional properties in `packages/protocol`), maintaining backwards compatibility with protocol v1.

| Message | Added Optional Fields | Semantics |
| :--- | :--- | :--- |
| `ClientCommand::LoadCatalog` | `requestId?: u64` | Monotonic client-assigned request ID for correlation. |
| `ClientCommand::SubscribeEpg` | `requestId?: u64` | Monotonic client-assigned request ID for EPG subscription. |
| `CoreEvent::CatalogSlice` | `requestId?: u64`, `filter?: String`, `sort?: String`, `query?: String`, `stale?: bool`, `revalidating?: bool`, `fetchedAtMs?: i64` | Echoes request correlation + full filter tuple so clients never poison cache keys on out-of-order or pushed SWR updates. |
| `CoreEvent::EpgSlice` | `requestId?: u64`, `stale?: bool`, `revalidating?: bool`, `fetchedAtMs?: i64` | Carries correlation and freshness metadata for EPG slices. |
| `CoreEvent::VodDetail` | `stale?: bool`, `revalidating?: bool`, `fetchedAtMs?: i64` | Extends existing `txId: u64` with SWR freshness metadata. |

**Push-update rule:** Background SWR refreshes initiated without a specific client `requestId` emit `requestId: None`, `stale: Some(false)`, `revalidating: Some(false)`, and the full canonical key tuple (`source`, `section`, `folderId`, `filter`, `sort`, `query`).

---

## 3. Freshness Matrix

The following matrix defines exact freshness bounds and invalidation triggers for every data type. Users must never see silently outdated state after a mutation, language switch, or midnight rollover.

| Data Type | Storage Layer | Fresh TTL | SWR Window | Hard-Stale Expiry | Mutation / Event Invalidation Rules |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **Channels** (`channels`) | `RamStore` + `SweetStore` | `15 min` (900 s) | `2 h` (7200 s) | `24 h` | Invalidate & refresh on `SetSystemPref(lang)` and auth sign-in/out. Patch `favourite` flags in-place in `RamStore` and cached catalog slices immediately on `ToggleFavourite`. Run `sanitize_channels_doc` on all write paths. |
| **Live EPG** (today / active window) | `RamStore` + `SweetStore` | `3 min` (180 s) | `15 min` (900 s) | `60 min` | Revalidate when current programme ends or `age >= 180 s`. Day-coverage check requires full day-bucket metadata (fetched flag + timestamp), never "any 1 overlapping programme". Preserve `description`/`subtitle` on all EPG paths. Invalidate on `SetSystemPref(lang)` and midnight rollover. |
| **Archive EPG** (past days `D-1..D-7`) | `RamStore` + `SweetStore` + client `EpgLocalStore` | `6 h` (21600 s) | `24 h` (86400 s) | `7 d` | Prune entries older than 7 days on both core (`purge_expired`) and client (`EpgLocalStore`). Invalidate on `SetSystemPref(lang)`. |
| **Provider Config & Excluded Genres** (`[1, 3]`) | In-memory `ConfigCache` (keyed by `locale`) | `30 min` (1800 s) | `2 h` (7200 s) | `6 h` | Keyed by `locale`. Clear immediately on `SetSystemPref(lang)`. Singleflight-coalesced; excluded-genre IDs cached per locale so Movies misses never fire 2 extra HTTP calls. |
| **Movies / Genres** (`movies`) | In-memory LRU + `SweetStore::swr_cache` + client SWR | `10 min` (600 s) | `1 h` (3600 s) | `12 h` | Invalidate locale entries on `SetSystemPref(lang)`. Patch `favourite` flag across all cached catalog sections on `ToggleFavourite`. |
| **Series** (`series`) | In-memory LRU + `SweetStore::swr_cache` + client SWR | `10 min` (600 s) | `1 h` (3600 s) | `12 h` | Same as Movies / Genres. |
| **Shows** (`shows`) | In-memory LRU + `SweetStore::swr_cache` + client SWR | `10 min` (600 s) | `1 h` (3600 s) | `12 h` | Same as Movies / Genres. |
| **VOD Detail** (`vod_detail` & `epg:` collections) | In-memory LRU (100 entries) + `SweetStore` (`title_detail` / `swr_cache`) | `15 min` (900 s) | `2 h` (7200 s) | `24 h` | Always read RAM/SQLite before calling `GetMovieInfo.json`. Cache `epg:` collections under the same SWR layer. Invalidate on `SetSystemPref(lang)` or `SetSystemPref(quality_cap)` if stream capability changes. |
| **Search** (`search`) | In-memory short LRU (32 entries) | `2 min` (120 s) | `5 min` (300 s) | `10 min` | Do not persist to SQLite. Clear on `SetSystemPref(lang)` or account change. |
| **Favourites** (`favourites`) | `StateStore` (SQLite WAL) — authoritative | `0 s` (always live) | N/A | N/A | Authoritative local DB. `ToggleFavourite` writes full metadata (`title`, `thumb`, `meta`), updates `RamStore` channel flags, patches/invalidates cached slices (`channels`, `movies`, `series`, `shows`, `favourites`), and broadcasts `SystemState` immediately. |
| **Continue Watching** (`continue`) | `StateStore` (SQLite WAL) — authoritative | `0 s` (always live) | N/A | N/A | Authoritative local DB. Updated on playback progress/stop; immediately invalidates cached `continue` slice and updates `SystemState.resumePositions`. |
| **Images** (`/cache/img` WebP & client LRU) | `RamStore::ImageCache` (25 MB) + client `CanvasBackend` / `PhoneImageCache` | `24 h` (immutable CDN) | `7 d` | LRU eviction | Strip Cloudflare `/cdn-cgi/image/.../` prefixes (re-validated against the SSRF allowlist) before hashing cache keys. Negative-cache HTTP/decode failures for `30 s` on backend and `15 s` on client (never cache errors permanently and never retry synchronously during render). |
| **YouTube** (`home`, `subscriptions`, `library`, `channel`, `search`) | In-memory SWR LRU (`64` entries) | `5 min` (300 s) (`2 min` for `search`) | `30 min` (1800 s) (`5 min` for `search`) | `6 h` | Singleflight-coalesced pagination. Invalidate on `SetSystemPref(active_yt_profile_id)`, `SetSystemPref(lang)`, or YouTube onboarding sign-in/out. |

### 3.1 Reconnect Freshness Rule

When `tvos-client` WebSocket transport reconnects after a disconnect, it marks all client-cached catalog, EPG, and detail entries as stale (`fetchedAtMs = 0`) and triggers a silent background SWR revalidation for the currently active view without clearing visible items or moving focus.

---

## 4. Cache Warmup & Predictive Prefetch Strategy

### 4.1 Startup Warmup Tiers

Boot must never block the WebSocket server or UI rendering on live upstream HTTP requests.

| Tier | Trigger | Targets | Behavior |
| :--- | :--- | :--- | :--- |
| **Tier 0 (Boot Instant)** | `CoreRuntime::new` | SQLite (`StateStore`, `SweetStore`) + tmpfs snapshot | Load cached channels, today EPG, favourites, and resume positions synchronously from local disk/tmpfs. Start WS/HTTP server immediately (`< 100 ms`). |
| **Tier 1 (Critical Live)** | Immediately after server listen (async) | Channels (`locale`), today's EPG window, provider config (`locale`) | Singleflight-coalesced refresh. Emits updated `Welcome`/`SystemState`/`EpgSlice` events if data changed. |
| **Tier 2 (Primary Catalogs)** | After Tier 1 completes (or `500 ms` delay) | SweetTV default `movies`, `series`, `shows`; YouTube `home` (if configured) | Runs under background concurrency semaphore (`max 2` concurrent tasks). Uses singleflight so boot never duplicates `GetConfiguration.json` or `GetChannels.json`. |
| **Tier 3 (Idle / Predictive Prefetch)** | Client idle (`>= 350 ms` after last keypress) | Next adjacent rail section (catalog metadata), next pagination slice when scrolling past 70% of current page, next-row visible + 1-row-ahead poster URLs via `prefetchImage` | Strictly low priority; immediately yields/cancels on new D-pad input. |

### 4.2 Raspberry Pi 3B+ (1 GB RAM / ARMv7) Resource Budget

| Resource | Hard Limit | Enforcement Mechanism |
| :--- | :--- | :--- |
| `RamStore` total budget | `45 MB` (range `40–50 MB`) | Existing `RamStoreConfig` byte accounting + LRU eviction. |
| `RamStore` WebP image cache | `25 MB` | Circular LRU (`ImageCache`) with normalized URL keys. |
| `SweetStore::swr_cache` (SQLite) | `500` rows / `16 MB` max payload | Evict oldest `updated_at` rows on write; run `purge_expired` on startup and every `30 min` background tick. |
| Background SWR / warmup HTTP concurrency | `3` permits max (Tier 2 capped at `2`) | Shared `tokio::sync::Semaphore`; never spawn unbounded `std::thread::spawn`. |
| `/cache/img` WebP transcode concurrency | `2` permits max | `tokio::task::spawn_blocking` guarded by a `Semaphore(2)` so CPU-bound `normalize_to_webp` never blocks Tokio async I/O threads. |
| Client `CanvasBackend` decoded image LRU | `192` entries AND `32 MB` estimated RGBA (`w * h * 4`) | Dual-cap eviction (entry count OR byte budget); survives `DESTROY_NODE` across tab switches. |
| Client `detailByIdRef` cache | `100` entries, `15 min` fresh / `2 h` SWR | Bounded LRU map in `useTvShellStore`. |
| Client `EpgLocalStore` (Phone Remote) | `7 days` retention | Prune expired programs on startup and on every write batch. |

---

## 5. Non-Blocking User Input Pipeline

### 5.1 Backend Input Isolation (`tvos-core` & `tvos-server`)

1. **Zero Head-of-Line Blocking:** Neither the WebSocket read loop (`crates/tvos-server/src/ws.rs`) nor the QuickJS host command loop (`crates/tvos-core/src/runtime.rs`) may `await` network I/O inline.
   - `KEY_INPUT`, binary touch frames, and cache-hit fast paths execute immediately on the command path (`< 2 ms`).
   - Network-backed commands (`LoadCatalog` on miss/hard-stale, `LoadVodDetail`, `SubscribeEpg` backfill) spawn onto a bounded Tokio task and return immediately so the loop continues draining `KEY_INPUT`.
2. **Unified Event Emission:** Every asynchronous task (`LoadCatalog`, `LoadVodDetail`, `SubscribeEpg`, background SWR refresh) must publish events through `EventBus::emit` (`emit_core_event`) so both WebSocket clients and the embedded QuickJS `scene_actor` stay synchronized.

### 5.2 Frontend Responsiveness (`tvos-client`)

1. **Immediate Local Focus (`< 16 ms`):** D-pad navigation updates focus coordinates locally without waiting for network replies.
2. **Settle-to-Render Skeleton Navigation (Rail & Category/Genre Chips — SWEET.TV + YouTube):**
   - **Zero Intermediate Thrash (Pi 3B+ CPU/RAM Savings):** When the user traverses left-rail sections or category/genre filter chips, move the focus highlight immediately (`0 ms`), and immediately switch the content area (grid/cards/hero) into a lightweight **Skeleton placeholder** (`settling` / `loading` state). Do **not** fire `LOAD_CATALOG`, do **not** read or render intermediate card grids, and do **not** decode intermediate posters while the user is still moving. This prevents wasted ARMv7 layout/paint cycles and avoids thrashing the `32 MB` decoded-image LRU cache with transient posters.
   - **Settle Window (`NAV_SETTLE_DEBOUNCE_MS = 280`):** Wait `280 ms` (tunable constant) after the last navigation keypress before committing the target — OR commit immediately (`0 ms`) if the user explicitly presses `OK`/`Enter` or moves focus directly into the content grid (`Right` from rail / `Down` from chips).
   - **Single Final Commit:** Once settled (or explicitly committed), commit the single final `(section, filter, sort, query)` target once. If cached, render immediately after settle (triggering silent background SWR revalidation if stale). If cold, keep the skeleton visible until `CATALOG_SLICE` arrives, then render the final content cleanly.
   - **Skeleton UI Slot:** Render lightweight card-shaped placeholder rectangles matching the grid layout in `@tvos/ui-kit` templates (`VodCinemaTemplate`, `TvArchiveTemplate`, `VideoStreamsTemplate`), keeping the markup simple for future UI/UX restyling.
   - **Search Input Debounce:** Debounce search text (`SEND_TEXT` / search catalog) by `250 ms` while typing; `0 ms` on explicit submit/Enter.
3. **Monotonic `requestId` & Exact Tuple Matching:**
   - Each logical view slot (SweetTV catalog, YouTube catalog, VOD detail, EPG subscription) maintains a monotonic `activeRequestId`.
   - Responses with `requestId < activeRequestId` are dropped immediately and never overwrite visible state or cache under a different key.
   - Cache insertion ALWAYS derives its cache key from the response payload's own `(source, section, folderId, filter, sort, query)` fields — never from a mutable `pendingKeyRef` or FIFO queue.
   - `VOD_DETAIL` validates `txId === activeVodDetailTxId` (or matching `item.id` on pushed SWR updates).
4. **Focus Preservation on Silent SWR Refresh:**
   - Before replacing `items` on an SWR update, capture `focusedItemId = items[focusedIndex]?.id`.
   - After applying the refreshed list, restore focus to the index of `focusedItemId` if present; otherwise clamp to `Math.min(focusedIndex, newItems.length - 1)`.
   - On `VOD_DETAIL` SWR refresh for the currently open `item.id`, preserve `detailSeasonIndex` and `detailEpisodeIndex` instead of resetting them to `0`.
   - Fix stale closures (`cur.sweettvSection` instead of captured `focus.sweettvSection`).
5. **Loading / Settling Skeleton vs True Empty State:**
   - Maintain explicit `settling` and loading flags (`sweettvLoading`, `youtubeLoading`, `vodDetailLoading`, `epgLoading`).
   - Render the lightweight loading skeleton / indicator when `(settling || loading) && items.length === 0` (or whenever `settling === true` during rail/chip traversal).
   - Render empty-state copy ("Пока пусто" / `noProgramInfo` / `comingSoon`) ONLY when `!settling && !loading && items.length === 0`.
   - Never kick focus out of the content grid to the header/empty button while `settling === true` or `loading === true`.
6. **Frame Coalescing & Image Resilience:**
   - Coalesce rapid `CanvasBackend.applyOps()` bursts into at most one `renderFrame()` per animation frame (with a synchronous flush option for unit tests).
   - Guard `resolveBackendImageUri` against double-proxying URLs that already start with `${cleanBase}/`.
   - Cache image errors with a `15 s` cooldown (never permanent, never retried synchronously inside React render).

---

## 6. Test Contract Matrix

Every invariant below must remain covered by automated tests in CI (`cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `npm.cmd run typecheck`, `npm.cmd run build`, `npm.cmd test`).

| ID | Invariant | Owner | Required Automated Test Verification |
| :--- | :--- | :--- | :--- |
| **TC-1** | SWR Fresh → Stale → Hard-Expired transitions | `tvos-core` | Unit test verifying fresh hit (no upstream call), stale hit (instant return with `stale=true, revalidating=true` + background refresh emitting fresh event), and hard-expired miss (upstream fetch). |
| **TC-2** | Singleflight inflight coalescing | `tvos-core` | Concurrent calls for the same catalog, config, VOD detail, EPG, token refresh, and `/cache/img` key execute exactly `1` upstream request. |
| **TC-3** | Non-blocking `KEY_INPUT` under slow network | `tvos-core` | Simulated slow (`500 ms+`) `LoadVodDetail` / `SubscribeEpg` / `LoadCatalog` does not delay subsequent `KEY_INPUT` handling on the same WS/JS loop. |
| **TC-4** | Async events reach both WS and `scene_actor` | `tvos-core` | Integration test verifying async `CatalogSlice` and SWR background updates route through `emit_core_event`. |
| **TC-5** | Mutation & locale invalidation | `tvos-core` | `ToggleFavourite` updates `RamStore` + cached slices across all sections with real title/thumb; `SetSystemPref(lang)` invalidates `ConfigCache` and locale caches. |
| **TC-6** | EPG full-day coverage & TTL refresh | `tvos-core` | A single midnight-spanning programme does not suppress full-day backfill; `subtitle` is preserved; stale live EPG revalidates. |
| **TC-7** | Image proxy normalization, non-blocking WebP & negative cache | `tvos-core` | Cloudflare `/cdn-cgi/image/...` URLs map to one cache key; WebP transcoding runs off async worker threads; failing URLs are negatively cached for `30 s`. |
| **TC-8** | YouTube SWR caching & bounded storage | `tvos-core` | Repeated YouTube catalog loads hit cache; `SweetStore::swr_cache` respects row/byte caps and `purge_expired`. |
| **TC-9** | Pure core boundary | `tvos-core` | `cargo test -p tvos-core --test core_purity` passes with zero provider leakage. |
| **TC-10** | Settle-to-Render skeleton navigation & search debounce | `tvos-client` | Rapid 8-step rail traversal and 10-step category chip traversal move focus immediately (`0 ms`), show lightweight skeleton while settling, fire `0` intermediate `LOAD_CATALOG` calls and decode `0` intermediate grids/posters, commit once after `280 ms` settle, and commit immediately (`0 ms`) on `OK`/`Enter` or entering the grid (`Right` from rail / `Down` from chips); search debounces `SEND_TEXT` (`250 ms`). |
| **TC-11** | Out-of-order response drop & zero cache poisoning | `tvos-client` | Older `CATALOG_SLICE` / `VOD_DETAIL` arriving after a newer request is dropped and never cached under the newer filter key (both `tv-shell` and `phone-remote`). |
| **TC-12** | Silent SWR update preserves focus & modal season | `tvos-client` | Background `CATALOG_SLICE` update preserves focused `item.id`; `VOD_DETAIL` SWR update preserves `detailSeasonIndex`. |
| **TC-13** | Loading indicator vs true empty state | `tvos-client` | Uncached section/chip/EPG/detail shows loading state while inflight and "Пока пусто" / empty copy only when `!loading && items.length === 0`. |
| **TC-14** | Renderer image LRU retention, byte cap & error cooldown | `tvos-client` | Images survive tab switches (`DESTROY_NODE`), enforce byte + entry caps, avoid double-proxying `/cache/img`, and retry failed URLs only after `15 s` cooldown. |
| **TC-15** | Reconnect SWR revalidation & EPG pruning | `tvos-client` | WS reconnect marks caches stale and revalidates active view; `EpgLocalStore` prunes entries older than `7 d`. |

---

## 7. Maintenance Runbook

### Diagnosing Stale Data
1. Check `fetchedAtMs`, `stale`, and `revalidating` on incoming `CATALOG_SLICE` / `EPG_SLICE` / `VOD_DETAIL` WebSocket frames.
2. Verify `SetSystemPref(lang)` and `ToggleFavourite` emit `SystemState` and invalidate matching `ConfigCache` / `SweetStore` keys.
3. Confirm `purge_expired` is running and `SweetStore::swr_cache` row count stays `<= 500`.

### Diagnosing Input Lag
1. Verify `KEY_INPUT` round-trip latency in `tvos-core` logs while a slow `LoadCatalog` or `SubscribeEpg` is inflight; any stall indicates an inline `.await` in `ws.rs` or `runtime.rs`.
2. Check that `/cache/img` WebP encoding runs inside `spawn_blocking` under the `Semaphore(2)` guard.
3. On `tvos-client`, verify `CanvasBackend.applyOps()` coalesces frames and rapid rail/chip traversal enters the `280 ms` settle-to-render skeleton state without intermediate `LOAD_CATALOG` bursts.

### Diagnosing Memory Pressure on Pi 3B+
1. Inspect `RamStore::stats()` (`total_bytes <= 45 MB`, `poster_bytes <= 25 MB`).
2. Confirm `CanvasBackend` image cache respects the `32 MB` RGBA byte budget and `192` entry cap.
3. Verify no background task uses unbounded `std::thread::spawn` and all warmup/SWR tasks acquire the bounded Tokio `Semaphore`.
