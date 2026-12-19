# HDRezka Integration Technical Analysis for `tvos-core`

This report specifies the architecture for integrating `hdrezka` VOD catalogs and streams into `tvos-core`.
The design targets the Raspberry Pi 3B+ (`1 GB` RAM, H.264 1080p hardware decode) and preserves `tvos-protocol` raw-fact contracts.

---

## 1. Catalog and Search Scraping (`ZeroUiMode::VodCinema`)

### 1.1 Scraping Endpoints and HTML Structure

`hdrezka` exposes HTML pages for catalog browsing and search rather than a documented JSON REST API:

- **Category and Genre Feeds:** `GET /{category}/` (`/films/`, `/series/`, `/cartoons/`, `/animation/`) with query sorting (`?filter=last|popular|soon|watching`) and path pagination (`/page/{n}/`).
- **Card Grid Nodes:** Each item card lives in `div.b-content__inline_item` with attributes `data-id` (numeric content ID) and `data-url` (relative slug). Child nodes provide poster `<img src>`, title text, subtitle metadata (`year, country, genre`), and badge tags (`series` season/episode status).
- **Detail Pages:** `GET /{category}/{genre}/{id}-{slug}.html` provides full synopsis, original title, IMDb/Kinopoisk ratings, poster, and translator tabs (`ul#translators-list li.b-translator__item` with `data-translator_id`).
- **Search:**
  - Quick autocomplete: `POST /engine/ajax/search.php` with form payload `q=<query>` returns lightweight HTML anchor rows.
  - Full paginated search: `GET /search/?do=search&subaction=search&q={query}&page={n}` returns standard `div.b-content__inline_item` cards.

### 1.2 Mirror Domain Rotation and Canonical IDs

`hdrezka` rotates mirror domains frequently due to regional blocks.
Hard-coding one hostname breaks resume history and user bookmarks whenever a mirror goes offline.

1. Maintain a prioritized mirror list in plugin configuration (default healthy mirrors plus user-supplied override domain).
2. Store **origin-independent canonical IDs** in `VodCatalogItem.id` (for example, `rezka:<numeric_id>` or `rezka:<numeric_id>:<relative_slug>`), never full mirror URLs.
3. On network timeout, DNS failure, HTTP `403`/`503`, or Cloudflare challenge page, mark the active mirror unhealthy with an exponential cooldown (default 10 minutes) and retry against the next mirror.
4. Normalize poster URLs to `cache://poster/rezka_<id>` via `tvos-store::RamStore::put_image`, keeping decoded bitmaps out of RAM until rendered by `tvos-scene`.

### 1.3 Mapping into `VodCatalogItem` (`ZeroUiMode::VodCinema`)

The adapter returns raw domain structs inside `CoreEvent::CatalogSlice` without UI hints or HTML fragments:

| Scraped Field | `tvos_protocol::types::VodCatalogItem` Field | Notes |
|---|---|---|
| `data-id` | `id` (`"rezka:<id>"`) | Mirror-independent stable key |
| Card badge / URL prefix | `kind` (`VodKind::Movie` or `VodKind::Series`) | Maps cartoons/anime into `Movie` or `Series` |
| Title node | `title` | Normalized UTF-8 text |
| Year / country / translator | `subtitle` | Concise metadata line |
| Detail synopsis | `description` | Sanitized plain text, HTML stripped |
| Poster `<img src>` | `poster_uri` (`"cache://poster/rezka_<id>"`) | Compressed to WebP in `RamStore` |
| Detail cover (if present) | `banner_uri` | Optional landscape artwork |
| Release year | `year` (`Option<u16>`) | Parsed 4-digit year |
| IMDb score | `imdb` (`Option<f64>`) | Optional rating |
| Season/episode DOM | `seasons` (`Option<Vec<VodSeason>>`) | Populated on detail lookup with `VodEpisode` |

Pagination maps page index `n` and card count (typically 36 items per page) into `CatalogSlice { offset, total, items }`.
Genre and sort chips map directly into `CatalogMetaOption` lists (`genres`, `sort_modes`).

---

## 2. Stream Resolution and De-obfuscation

### 2.1 AJAX Stream Endpoints (`get_cdn_series` / `get_movie`)

Detail pages initialize player metadata inside `sof.tv.initCDNSeriesEvents(...)` or `sof.tv.initCDNMoviesEvents(...)`, including the default `data-translator_id`.
Stream resolution uses `POST /ajax/get_cdn_series/?t=<epoch_ms>` with `Content-Type: application/x-www-form-urlencoded` and `X-Requested-With: XMLHttpRequest`:

- **Fetch Movie Streams:** `id=<movie_id>&translator_id=<tid>&is_camrip=0&is_ads=0&is_director=0&action=get_movie`
- **Fetch Series Seasons/Episodes:** `id=<series_id>&translator_id=<tid>&action=get_episodes` (returns HTML fragments for `#simple-seasons-tabs` and `#simple-episodes-list-*`)
- **Fetch Episode Streams:** `id=<series_id>&translator_id=<tid>&season=<s>&episode=<e>&action=get_stream`

The JSON response returns `{ "success": true, "url": "<obfuscated>", "subtitle": "<sub_map>", "subtitle_lns": {...} }`.

### 2.2 Stream URL De-obfuscation

`hdrezka` obfuscates the `url` string to block naive regex extraction:

1. Check for the `#h` (or `#i`) prefix indicating the trash-token Base64 envelope.
2. Strip the leading 2-byte prefix (`#h`), then repeatedly remove known static noise markers and `//_//` separator tokens injected at random offsets.
3. Base64-decode the cleaned string to yield a comma-separated quality map.
4. Note on XOR variants: older/mirror player builds occasionally apply a rotating XOR byte key before Base64 or require extracting the current trash dictionary from `playerjs` script assets; keep de-obfuscation inside the hot-updatable plugin script so mirror changes do not require recompiling `tvos-core`.

### 2.3 Quality Map and `720p` ABR Cap at `speed > 1.25`

After decoding, each entry follows `[<quality>]<mp4_url> or <hls_url>`:

```text
[360p]https://.../360.mp4:hls:manifest.m3u8,
[480p]https://.../480.mp4:hls:manifest.m3u8,
[720p]https://.../720.mp4:hls:manifest.m3u8,
[1080p]https://.../1080.mp4:hls:manifest.m3u8,
[1080p Ultra]https://.../1080p.mp4:hls:manifest.m3u8
```

Resolution selection in `tvos-player` must honor `PlayerSnapshot.abr_cap` and `SystemStateSnapshot.quality_cap`:

- **Normal speed (`1.0x`, `1.25x`):** Pick the highest H.264 stream up to `system.quality_cap` (`1080p` default; skip `1080p Ultra` when bitrate exceeds Pi 3B+ 20 Mbps decode headroom or if `quality_cap == AbrCap::P720`).
- **Fast playback (`speed > 1.25`, i.e., `1.5x` or `2.0x`):** `tvos-player` sets `abr_cap = AbrCap::P720` automatically. Select the `[720p]` HLS/MP4 variant (falling back to `[480p]` if absent) and apply `framedrop=vo`, `vd-lavc-skipframe=nonref`, and `vd-lavc-skiploopfilter=nonref` on `libmpv` so the Pi 3B+ H.264 decoder sustains `1.5x`–`2.0x` without frame stutter.
- **Codec Note:** Prefer `.m3u8` (HLS) over progressive `.mp4` when both appear so `libmpv` seeks cleanly with bounded `demuxer-max-bytes`.

---

## 3. Playback Compatibility (`libmpv`)

### 3.1 HTTP Headers

`hdrezka` CDN nodes validate request headers on manifest and segment fetches and reject bare media client requests with HTTP `403`.

- Pass `Referer: https://<active-mirror>/` and the matching `User-Agent` string to `libmpv` using `http-header-fields` and `user-agent` options.
- **Secret Isolation:** Treat resolved CDN URLs (`url` from `get_stream`/`get_movie`) and header cookies as transient playback state in RAM only. Never write resolved CDN URLs or session cookies to `tvos-store` SQLite tables (`StateStore`, `SweetStore`, `QuickResumeCapsule`) or logs.

### 3.2 Speed and Audio Filters

Configure `libmpv` identically to `SWEET.TV` VOD streams per `SPEC.md` Section 4.3:

- `hwdec=auto-safe`
- `af=scaletempo2` (with automatic fallback to `scaletempo`) to preserve vocal pitch at `1.25x`, `1.5x`, and `2.0x`
- `cache=yes`, `cache-secs=15`, and bounded `demuxer-max-bytes` for 1 GB Pi 3B+ safety

### 3.3 Subtitle Format Mapping (`SRT` / `VTT`)

`hdrezka` returns subtitles as a comma-delimited string: `[Ukrainian]https://.../uk.vtt,[English]https://.../en.srt`.

- Parse each `[Label]URL` entry into `SubtitleTrack { lang, label, url }` inside `StreamSpec` (`crates/tvos-plugins/src/types.rs`).
- Infer `.vtt` vs `.srt` format from the URL path or `WEBVTT` header when calling `libmpv` `sub-add`, propagating `Referer` and `User-Agent` headers.

---

## 4. Anti-Bot Mitigation and Casting Considerations

### 4.1 Cloudflare, WAF, and Geo-Block Constraints

`hdrezka` mirrors sit behind Cloudflare WAF, IP-reputation rules, and regional geo-blocks.

- **Mirror List + Residential IP:** Run HTTP requests directly from the home LAN Pi (`tvos-services` / `tvos-plugins`) using the user's residential IP rather than cloud proxies.
- **Rate Limits:** Throttle detail and episode fetches with a short per-mirror token bucket and cache catalog/detail metadata (never stream URLs) in `RamStore` SWR cache.
- **Failure Reporting:** When an active mirror returns an interactive Cloudflare Turnstile (`403` / `cf-mitigated: challenge`) across all configured mirrors, emit `CoreEvent::CommandError { code: CommandErrorCode::StreamUnavailable }` with a clear prompt for Web Video Caster handoff.

### 4.2 Why Headless Chromium Is Excluded on Pi 3B+

Running headless Chromium or Playwright on the Raspberry Pi 3B+ (`1 GB` RAM) to solve JavaScript challenges is explicitly excluded:

1. **Memory Exhaustion:** A single headless Chromium tab + V8 + GPU/renderer processes consumes `350–600 MB` RSS. Combined with `tvos-core` (`tvos-scene` OpenGL ES + `45 MB` `RamStore` + `libmpv` demuxer cache + kernel/DRM buffers), total memory exceeds `1 GB`, triggering `zram` thrashing and OOM kills.
2. **CPU Starvation:** Cloudflare challenge verification pegs all four Cortex-A53 cores, stalling `libmpv` audio/video threads and `tvos-scene` 60 FPS frame pacing.
3. **Existing `media-stick` Precedent:** `media-stick` confines Chromium strictly to isolated `web-app@.service` units that stop Kodi completely; background scraping cannot run Chromium alongside active playback.

### 4.3 Phone Remote `Web Video Caster` Handoff via `tvos-plugins`

When server-side scraping hits an interactive Cloudflare JS challenge, the user's phone already holds a full mobile browser on the same residential LAN.
`tvos-plugins::WebVideoCasterHandoff` supports a zero-browser fallback path:

1. The user opens `hdrezka` in a casting browser (or pastes a resolved `.m3u8` / `.mp4` link) on the Phone Remote PWA.
2. The phone extracts the clean `.m3u8` or `.mp4` URL (and optional `Referer` / `User-Agent` headers) and sends a handoff request over the Phone Remote `/ws` or HTTP API.
3. `tvos-plugins::WebVideoCasterHandoff::validate_and_normalize` validates the `HandoffRequest` payload (`crates/tvos-plugins/src/handoff.rs`):
   - `validate_stream_url` enforces `http://` or `https://` schemes, rejects whitespace, control bytes, and embedded credentials, and accepts only `.m3u8` or `.mp4` paths.
   - `sanitize_headers` restricts headers to `ALLOWED_PLAYBACK_HEADERS` (`User-Agent`, `Referer`, `Origin`, `Accept`, `Accept-Language`, `Range`), rejects CR/LF/NUL bytes, and validates `Referer`/`Origin` URLs.
   - Sets `browser_launched: false` so `tvos-core` launches zero browser processes.
   - **Recommended Hardening:** Add loopback/link-local/RFC-1918 IP blocking in `validate_stream_url` and run `tvos_protocol::secrets::contains_secret_pattern` on handoff URLs and headers before playback.
4. `tvos-core` dispatches the validated `StreamSpec` directly to `tvos-player` (`libmpv`), preserving `720p` high-speed ABR capping, `scaletempo2`, and Phone Remote timeline scrubbing.

---

## 5. Recommended Integration Architecture in `tvos-core`

Split responsibilities across `tvos-plugins`, `tvos-services`, and `tvos-core` without touching `tvos-protocol` raw-fact contracts:

```text
  tvos-scene (tv-shell) / Phone Remote (/ws)
         │  ClientCommand::LoadCatalog / PlayContent (raw IDs only)
         ▼
  tvos-services (hdrezka optional bridge)
    ├── Mirror health table & SWR catalog cache (via tvos-store::RamStore)
    ├── HTTP fetch transport (rate-limited, residential IP, no Chromium)
    ├── Fallback: routes Phone Remote clean .m3u8/.mp4 via WebVideoCasterHandoff
    │
    ▼  passes raw HTML/JSON bytes into sandbox
  tvos-plugins (QuickJS rquickjs / WASM wasmi sandbox)
    ├── 16 MiB memory cap, 500 ms JS timeout / 1M WASM fuel cap
    ├── Zero filesystem / process access; validated by validate_plugin_manifest_and_probe
    ├── Parses HTML cards -> ZeroUiMode::VodCinema -> Vec<VodCatalogItem>
    └── De-obfuscates get_cdn_series -> StreamSpec { url, headers, qualities, subtitles }
         │
         ▼  returns validated raw domain facts
  tvos-player (libmpv) & tvos-server (/ws)
    ├── Applies AbrCap::P720 at speed > 1.25 + Referer/User-Agent headers
    └── Never persists CDN stream URLs or secret headers in tvos-store
```

### Key Architectural Advantages

1. **Hot-Updatable Scraping Logic:** Placing HTML selectors and `hdrezka` stream de-obfuscation inside a `tvos-plugins` QuickJS (`rquickjs`) or WASM (`wasmi`) module lets maintainers update mirror rules and `#h` noise-token lists by shipping a small plugin bundle, without recompiling the Rust `tvos-core` binary.
2. **Hard Resource Isolation:** `rquickjs` enforces a `16 MiB` heap limit and `500 ms` execution timeout (`wasmi` enforces `1_000_000` fuel), preventing malformed HTML from hanging the `tvos-core` event loop or leaking memory on Pi 3B+.
3. **Strict `tvos-protocol` Purity:** `tvos-plugins` outputs only typed `ZeroUiMode::VodCinema` facts (`VodCatalogItem`, `VodSeason`, `VodEpisode`, `StreamSpec`). `tvos-scene` renders native `Taffy` + `FemtoVG` cards identically to `SWEET.TV` and `YouTube`, while `tvos-services` exposes `hdrezka` as an optional disabled-by-default service adapter with zero protocol changes.
4. **Secret-Safe Failover:** `validate_plugin_manifest_and_probe` and `tvos_protocol::secrets::guard_no_secrets` reject any plugin output or state capsule containing cookies, auth headers, or token patterns, while `WebVideoCasterHandoff` cleanly bridges anti-bot edge cases from the phone.
