# Client Caching, Networking & Non-Blocking Input Guide

This guide summarizes the `tvos-client` responsibilities for zero-perceived-latency networking, SWR caching, and `< 16 ms` D-pad responsiveness. For the full cross-repository architecture, Freshness Matrix, warmup tiers, and Pi 3B+ resource budgets, see the canonical specification in `tvos-core/docs/caching-network-input.md`.

> **Purity & Dependency Rules:** Keep `packages/reconciler/src/` strictly provider-agnostic and keep `packages/protocol` at `0` runtime npm dependencies.

---

## 1. Protocol Correlation & SWR Metadata (`packages/protocol`)

All new fields are optional so protocol v1 remains backwards compatible:

- **`LOAD_CATALOG` / `SUBSCRIBE_EPG`:** Attach a monotonic `requestId?: number`.
- **`CATALOG_SLICE`:** Read `requestId?: number`, echoed `filter?`, `sort?`, `query?`, and freshness metadata (`stale?`, `revalidating?`, `fetchedAtMs?`).
- **`EPG_SLICE`:** Read `requestId?: number`, `stale?`, `revalidating?`, `fetchedAtMs?`.
- **`VOD_DETAIL`:** Validate `txId` against the active request and read `stale?`, `revalidating?`, `fetchedAtMs?`.

---

## 2. Non-Blocking Input & Request Lifecycle (`apps/tv-shell`, `apps/phone-remote`)

1. **Immediate Focus (`< 16 ms`):** D-pad presses update local focus state synchronously without waiting for network replies.
2. **Settle-to-Render Skeleton Navigation (`NAV_SETTLE_DEBOUNCE_MS = 280`):**
   - **Rail & Category/Genre Chip Traversal (SWEET.TV + YouTube):** Move the focus highlight immediately (`0 ms`) and switch the content area into a lightweight **Skeleton placeholder** (`settling` / `loading` state) instead of rendering intermediate sections/categories or thrashing cache, network, or poster decoding on every keypress (preserving Pi 3B+ CPU and the `32 MB` RGBA texture cache).
   - **Settle & Explicit Commit:** Fire `0` `LOAD_CATALOG` commands while moving. Commit the single final `(section, filter, sort, query)` target once after `280 ms` of idle — OR commit immediately (`0 ms`) on `OK`/`Enter` or when moving focus directly into the content grid (`Right` from rail / `Down` from chips).
   - **Cached vs Cold Commit:** After settle, render cached data immediately (revalidating silently if stale); if cold, keep the skeleton visible until `CATALOG_SLICE` arrives.
   - **Skeleton UI Slot:** Use lightweight card-shaped placeholder rectangles in `@tvos/ui-kit` templates (`VodCinemaTemplate`, `TvArchiveTemplate`, `VideoStreamsTemplate`) so they remain easy to restyle later.
   - **Search Debounce:** Debounce search inputs (`SEND_TEXT` / search catalog) by `250 ms` while typing; `0 ms` on explicit submit.
3. **Monotonic `requestId` & Zero Cache Poisoning:**
   - Drop any `CATALOG_SLICE` or `EPG_SLICE` with `requestId < activeRequestId` for its logical slot.
   - Drop any `VOD_DETAIL` whose `txId` does not match the active detail request (unless it is a server-pushed SWR update for the currently open `item.id`).
   - Always compute the cache key from the incoming response's own `(source, section, folderId, filter, sort, query)` fields — never from a mutable `pendingKeyRef` or FIFO queue.
4. **Client SWR Cache & TTLs:**
   - Track `fetchedAtMs` per cached catalog slice, VOD detail (`100`-entry LRU cap), and EPG day bucket.
   - Follow the canonical Freshness Matrix in `tvos-core/docs/caching-network-input.md` (e.g., `10 min` fresh / `1 h` SWR for Movies/Series/Shows; `3 min` fresh / `15 min` SWR for Live EPG; `15 min` fresh / `2 h` SWR for VOD Detail; `5 min` fresh / `30 min` SWR for YouTube).
   - On WebSocket reconnect (`ws-transport.ts`), mark client caches stale (`fetchedAtMs = 0`) and silently revalidate the active view without clearing visible items.
   - Prune `EpgLocalStore` entries older than `7 days` in both memory and IndexedDB.
5. **Focus Preservation & Loading vs Empty States:**
   - Anchor grid focus by `focusedItemId` across silent SWR refreshes; clamp index only if the item disappeared.
   - Never reset `detailSeasonIndex` when an SWR `VOD_DETAIL` update arrives for the already-open item.
   - Maintain explicit `settling`, `sweettvLoading`, `youtubeLoading`, `vodDetailLoading`, and `epgLoading` flags. Show the lightweight skeleton / loading indicator while `settling` or when `loading && items.length === 0`. Render "Пока пусто" / `noProgramInfo` / `comingSoon` only when `!settling && !loading && items.length === 0`.
   - Never kick focus out of the grid while `settling === true` or `loading === true`.
   - Avoid calling `Date.now()` directly inside React render bodies when computing memoized EPG slices; use a periodic tick state instead.
6. **Idle Predictive Prefetch:**
   - After `>= 350 ms` of D-pad idle, prefetch the next-row poster images via `prefetchImage(src)` and optionally warm the adjacent rail section at low priority.

---

## 3. Renderer & Image Cache (`packages/reconciler`, `apps/phone-remote`)

1. **Dual-Cap Image LRU:** `CanvasBackend` retains decoded images across `DESTROY_NODE` tab switches and enforces both `192` max entries and a `32 MB` estimated RGBA byte cap (`width * height * 4`).
2. **Error Cooldown (No Permanent Error Caching / No Render Loops):** Cache failed image loads with a `15 s` cooldown. Never permanently brick a poster on a single transient error, and never trigger retries synchronously during React render.
3. **Self-Origin Proxy Guard:** `resolveBackendImageUri` must skip proxying URLs that already start with `${cleanBase}/` to prevent double-proxying `/cache/img`.
4. **Frame Coalescing:** Coalesce rapid `CanvasBackend.applyOps()` batches (`16 ms` burst window) to avoid redundant synchronous 1080p repaints within the same frame (keeping a synchronous flush path for deterministic tests).

---

## 4. Client Test Invariants (`npm.cmd test`)

Run `npm.cmd run typecheck`, `npm.cmd run build`, and `npm.cmd test` after every change. Tests must enforce:

- **TC-10:** Rapid 8-step rail traversal and 10-step category chip traversal move focus immediately (`0 ms`), show lightweight skeleton during movement, emit `0` intermediate `LOAD_CATALOG` calls, commit once after `280 ms` settle, and commit immediately (`0 ms`) on `OK`/`Enter` or entering the grid (`Right` from rail / `Down` from chips); search debounces `SEND_TEXT` (`250 ms`).
- **TC-11:** Out-of-order `CATALOG_SLICE` and `VOD_DETAIL` replies are dropped and never poison other cache keys (`tv-shell` and `phone-remote`).
- **TC-12:** Silent SWR updates preserve focused `item.id` and `detailSeasonIndex`.
- **TC-13:** Loading state renders while inflight; "Пока пусто" / empty copy renders only when `!loading && items.length === 0`.
- **TC-14:** `CanvasBackend` retains images across tab switches, enforces byte + entry caps, guards against double-proxying, and enforces the `15 s` error cooldown.
- **TC-15:** WebSocket reconnect triggers silent SWR revalidation; `EpgLocalStore` prunes expired programs (`> 7 d`).
