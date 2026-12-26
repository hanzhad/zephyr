# Zephyr V2 Architecture Specification

**Status:** Approved for Implementation (`READY_FOR_OWNER`)
**Target Platform:** Raspberry Pi 3B+ (VideoCore IV, GLES 2.0, headless `systemd`) and local PC simulator / CI
**Scope:** Documentation only. This specification defines the finalized Zephyr V2 micro-library architecture, seam contracts, audit resolution record, executable contract tests, and delivery roadmap.

**Doc Index:**
- [UI_UX_SPEC.md](./UI_UX_SPEC.md) — 10-foot TV D-pad navigation, `BACK` routing, visual budget, `[gpu/blur]` ban, and simulator parity.
- [DEV_WORKFLOW.md](./DEV_WORKFLOW.md) — Parallel UI and Backend/OS streams, `< 5 s` offline tests, hardware smoke binaries, and PR rules.
- [PI_DEPLOY_RUNBOOK.md](./PI_DEPLOY_RUNBOOK.md) — Raspberry Pi 3B+ safety invariants, `arm64` cross-build, reversible deploy/rollback, and secret hygiene.
- [HARDWARE_ACCEPTANCE.md](./HARDWARE_ACCEPTANCE.md) — Physical Pi 3B+ verification checklist and open V1 defect closure tracking.

---

## 1. Four Engineering Laws & DI Strategy

All V2 crates and packages MUST obey four engineering laws.

### Law 1: Single Responsibility Principle (SRP)
- Each crate, module, and function owns one bounded responsibility.
- Do not mix domain logic, transport framing, persistence, and rendering inside one crate.
- Replace monolithic files (for example, legacy `runtime.rs` and `useTvShellStore.ts`) with small, cohesive micro-libraries.

### Law 2: Functional Core, Imperative Shell
- Separate pure state machines, selectors, validators, and reducers from I/O, timers, network calls, filesystem access, and FFI.
- Pure core crates MUST run deterministically offline with injected fakes and zero hardware, network, or clock globals.
- Imperative shell crates execute side effects strictly from typed commands or effect enums emitted by the core.

### Law 3: One External or OS API = One Typed Wrapper
- Isolate every external SDK, C library, or OS API inside exactly one typed wrapper crate.
- No other crate may import the wrapped dependency directly.

| External / OS API | Sole Owner Wrapper Crate |
|---|---|
| `alsa` (ALSA PCM & mixer) | `hal-alsa` |
| BlueZ / D-Bus (`zbus`) | `hal-bluetooth` |
| DRM / KMS, GBM, EGL, GLES 2.0 | `hal-drm-egl` |
| `rusqlite` (SQLite WAL & FTS5) | `sqlite-core` |
| `reqwest` (HTTPS client & rustls) | `http-reqwest` |

Additional single-owner boundaries enforce the same rule for `libmpv` (`player-mpv`), `evdev` (`hal-input`), `/dev/cec*` (`hal-cec`), Wi-Fi/netlink (`hal-wifi`), `axum`/WebSocket (`kernel-transport-ws`), and `react-reconciler` (`ui-react-host`).

### Law 4: Bottom-Up Layered Dependencies & Constructor Injection DI
- Dependencies flow strictly upward from abstract ports and pure DTOs to concrete implementations and the root binary.
- All runtime wiring uses manual Constructor Injection: `new(dep: Arc<dyn Port>, ...)`.
- Do NOT use a DI container framework (for example, `shaku`).
- `app` is the single Composition Root. Only `app` instantiates concrete adapters and connects them through trait ports.

---

## 2. System Topology & Prefix-Free Micro-Library Catalog

Every V2 crate and package uses a strict prefix-free name. Do not add a `zephyr-` prefix to any crate or package name.

### 2.1 High-Level Dependency Topology

```mermaid
flowchart TD
    L0["L0: contracts, http-port, http-reqwest"]

    OS["Block 1: OS<br/>hal-*, audio*, display*, player-mpv, compositor, os-runtime"]
    DATA["Block 2: Data<br/>sqlite-core, search, catalog*, userstate*, vault*, blob-*, imgdec*, asset-pipeline, data-bundle"]
    PROV["Block 3: Providers<br/>provider-auth, provider-stream, provider-registry, provider-sweettv, provider-youtube, provider-mock, provider-testkit"]
    KERN["Block 4: Kernel<br/>kernel-ports, kernel-playback, kernel-device, kernel-catalog, kernel-health, kernel-eventbus, kernel-router, kernel, kernel-transport-*"]
    UI["Block 5: UI<br/>ui-ports, ui-tokens, ui-focus, ui-kernel-client, ui-viewmodels, ui-scene-ir, ui-react-host, ui-kit-tv, ui-screen-tv, ui-remote-pwa, ui-simulator"]

    APP["Root Composition Root: app"]

    L0 --> OS
    L0 --> DATA
    L0 --> PROV
    L0 --> KERN
    L0 --> UI

    OS --> APP
    DATA --> APP
    PROV --> APP
    KERN --> APP
    UI --> APP
```

**Compile-time edge rule:** Domain blocks depend ONLY on L0 (`contracts`, and `http-port` where needed). There are zero compile-time edges between domain blocks. Only `app` depends on all five domain blocks to wire trait objects.

**Runtime call direction (acyclic):**
- `UI -> Kernel -> {Providers, Data, OS}`
- `Providers -> Data` (`ScopedSecretVault` only)
- `ui-screen-tv -> Data` (`AssetPixelReadPort`, read-only RGBA)
- `ui-screen-tv -> OS` (`DisplaySurfacePort`, 1-slot `UiFrame` mailbox)

### 2.2 L0 — Shared Contracts & HTTP Transport (3 Crates)

| Name | Kind | Responsibility |
|---|---|---|
| `contracts` | Abstract Port / Schema | Pure DTOs, `ts-rs` schemas, `Redacted*` types, `ClockPort`, `CancelToken`, `SystemTelemetryPort`, `OsCommandPort`, `DisplaySurfacePort`, `MediaProvider`, `ProviderRegistry`, `ProviderError`, `CatalogIngestPort`, `CatalogSyncBatch`, `EpgSyncBatch`, `DataReadPort`, `UserStatePort`, `AssetControlPort`, `AssetPixelReadPort`, `AssetAllowlistPort`, `ScopedSecretVault`, `UiFrame`, `DrawOp`, `TextureKey`, `TextureFormat`, `ViewportSpec`, `KernelProtocol v1`, and `KernelErrorCode`. Zero I/O, OS, DB, HTTP, or UI dependencies. |
| `http-port` | Abstract Port | Transport-agnostic `HttpTransport`, `HostPolicy`, `HostScopedHttp`, `HttpRequest`, `HttpResponse`, `HttpError` (including `SsrfBlocked`), `OfflineReason`, and feature-gated `pub mod fake` (`FakeHttpTransport`). |
| `http-reqwest` | Concrete Impl | Sole `reqwest` (`rustls`, `cookie_store(false)`) implementation of `HttpTransport`. Enforces `HostPolicy` auth-host pinning, manual redirect loop, cross-host header stripping, resolved-IP SSRF denial, body caps, and `< 50 ms` `CancelToken` abort. Wired only in `app`. |

### 2.3 Block 1 — OS (`os-runtime` Domain, 16 Crates)

| Name | Kind | Responsibility |
|---|---|---|
| `hal-alsa` | Typed HAL Wrapper | Sole `alsa` wrapper providing typed PCM playback, EDID/ELD probe, and mixer control without `XDG_RUNTIME_DIR`. |
| `hal-bluetooth` | Typed HAL Wrapper | Sole BlueZ / D-Bus wrapper managing adapter scan, pair, connect, disconnect, and emitting pure `BtEvent::A2dpReady` / `A2dpLost` with zero audio deps. |
| `hal-drm-egl` | Typed HAL Wrapper | Sole DRM/KMS, GBM, EGL, and GLES 2.0 wrapper (`/dev/dri/card*`, `<= 64 MiB` texture LRU, context epoch tracking). |
| `hal-wifi` | Typed HAL Wrapper | OS network/Wi-Fi adapter (`netlink`/`iw`/`wpa_supplicant`) emitting `NetworkStatus` (`Online \| LocalOnly \| Offline`, band, RSSI) and Wave 2 provisioning. |
| `hal-cec` | Typed HAL Wrapper | `/dev/cec*` TV power, active-source commands, and CEC remote key decoding with graceful `Unavailable` degradation. |
| `hal-input` | Typed HAL Wrapper | `InputSource` port and Linux `/dev/input/event*` (`evdev`) reader normalizing USB/BT/IR remote scancodes into canonical `HardwareKey`s. |
| `audio` | Abstract Port + Router | `AudioOutput` trait, `AudioError` (including `NoHardwareMixer`), `BtEndpointEvent`, and single-owner `AudioRouter` fallback FSM. |
| `audio-hdmi` | Concrete Impl | Implements `AudioOutput` for RPi HDMI (`vc4hdmi` / `bcm2835 HDMI`) over `hal-alsa`. |
| `audio-jack` | Concrete Impl | Implements `AudioOutput` for RPi 3.5 mm analog jack (`bcm2835 Headphones`) over `hal-alsa`. |
| `audio-bt` | Concrete Impl | Implements `AudioOutput` for Bluetooth A2DP sinks driven by injected `BtEndpointEvent`s (zero BlueZ/D-Bus deps). |
| `display` | Abstract Port | `DisplayOutput`, `VideoRenderBridge`, opaque `VideoInteropToken`, and `DisplayError` with zero DRM/GBM/EGL/C FFI types. |
| `display-hdmi` | Concrete Impl | Implements `DisplayOutput` for RPi 3B+ VideoCore IV over `hal-drm-egl`. |
| `display-sim` | Concrete Impl | Implements `DisplayOutput` for PC desktop and headless CI (`winit`/GL or Mesa `llvmpipe`) rendering the identical 6-variant `DrawOp` stream. |
| `player-mpv` | Media Executor | Wraps `libmpv` and local CDM (`<= 32 MiB` demuxer cap, `PlaybackGen` fencing, `< 50 ms` stop, mandatory log redaction, softvol fallback). |
| `compositor` | Compositor | Dedicated vsync loop owning `DisplaySurfacePort` (1-slot `UiFrame` mailbox), `DisplayOutput`, and `VideoRenderBridge`. Enforces atomic `UiOnly` and `surface_epoch` resets. |
| `os-runtime` | Domain Facade | Implements `OsCommandPort`, `DisplaySurfacePort`, and Linux `SystemTelemetryPort` via constructor DI. Bridges `hal-bluetooth` events into `audio-bt` and `hal-cec`/`hal-input` into `OsEvent::HardwareKey`. |

### 2.4 Block 2 — Data (`data-bundle` Domain, 15 Crates)

| Name | Kind | Responsibility |
|---|---|---|
| `sqlite-core` | Typed DB Wrapper | Sole `rusqlite` wrapper: WAL pool (1 writer + 2–4 readers), Pi PRAGMAs (`cache_size=-12000`, `mmap_size=0`, `busy_timeout=3000`), migrations, and `CorruptDb` quarantine. |
| `search` | Abstract Port | `SearchIndex` trait, `SearchQuery`/`SearchHit`, `SearchError`, Unicode/Cyrillic normalization (`pub mod norm`), and feature-gated `pub mod mem`. |
| `catalog` | Abstract Port | `CatalogStore` trait, pure `ClockPort`-based SWR freshness evaluator, and feature-gated `pub mod mem`. |
| `catalog-sqlite` | Concrete Impl | SQLite WAL catalog + EPG store over `sqlite-core` with atomic `sync_gen` ingest, tombstone pruning, and embedded FTS5 (`pub mod fts5`). |
| `userstate` | Abstract Port | `UserStateStore` trait, pure `ProgressDebouncer` (`10 s` SD-card coalesce), and feature-gated `pub mod mem`. |
| `userstate-sqlite` | Concrete Impl | Isolated SQLite WAL user-state store (`user.db`) over `sqlite-core` with backup-before-recovery on `CorruptDb`. |
| `vault` | Abstract Port | `SecretVaultBackend` trait, `VaultStatus`, `VaultError`, `ScopedVaultAdapter`, and feature-gated `pub mod mem`. |
| `vault-encfs` | Concrete Impl | `ChaCha20-Poly1305` (96-bit random nonce, AAD=`provider \|\| slot`) encrypted file vault with `0600` keyfile auto-unlock (Wave 1) and atomic rename. |
| `vault-ram` | Concrete Impl | Ephemeral RAM-only (`zeroize` + optional `mlock`) encrypted vault starting `Locked` for hardened/guest sessions (Wave 2). |
| `blob-cache` | Abstract Port | `BlobCache` trait for byte-budgeted L2 compressed asset storage and feature-gated `pub mod mem`. |
| `blob-disk` | Concrete Impl | Content-addressed sharded Disk LRU (`256 MiB` cap), atomic `tmp -> fsync -> rename`, orphan sweep, and `ENOSPC` 50% emergency eviction. |
| `imgdec` | Abstract Port | `ImageDecoder` trait (`decode_and_scale` to premultiplied RGBA8888), `DecodeError`, and feature-gated `pub mod stub`. |
| `imgdec-cpu` | Concrete Impl | Bounded 2-thread CPU decoder/scaler for WebP/JPEG/PNG targeting exact `AssetVariant` dimensions before L1 insert. |
| `asset-pipeline` | Orchestrator | Implements `AssetControlPort`, `AssetPixelReadPort`, `AssetAllowlistPort`, and embedded `48 MiB` L1 `LruPixelCache` (`pub mod ram_lru`) over `Arc<dyn HttpTransport>`. |
| `data-bundle` | Domain Facade | Feature-gated composition crate exposing `DataBundle` and `CatalogIngestPort` allowlist validation to `app`. |

### 2.5 Block 3 — Providers (7 Crates)

| Name | Kind | Responsibility |
|---|---|---|
| `provider-auth` | Shared Helper | Generic `AuthCoordinator<R: TokenRefresher>` with generation-fenced singleflight `401` refresh, token rotation via `ScopedSecretVault`, and `VaultLocked` pass-through. |
| `provider-stream` | Shared Helper | `StreamResolverCore` for DRM fail-fast checks, Pi-safe format ranking (`<= 720p` H.264), playback header sanitization, and `StreamSpec` assembly. |
| `provider-registry` | Shared Helper | `DefaultProviderRegistry` routing by `ProviderId`, per-provider concurrency `Semaphore`, `RateLimited` cooldown tracking, and `allowed_asset_hosts` export. |
| `provider-sweettv` | Concrete Impl | SWEET.TV wire adapter pinned to `api.sweet.tv` (auth, Live TV/VOD/EPG sync, HLS/DASH, Widevine fail-fast). |
| `provider-youtube` | Concrete Impl | YouTube wire adapter pinned to `www.youtube.com` / `www.googleapis.com` (InnerTube browse/search and `/player` extraction). |
| `provider-mock` | Concrete Impl (Offline) | Deterministic in-memory `MediaProvider` with fixture catalog/EPG and fault injection for zero-network dev and CI. |
| `provider-testkit` | Test Helper (dev-only) | Canary secret-leak tracer and generic `run_provider_compliance_suite::<P>()` reusing `http-port::fake`. |

### 2.6 Block 4 — Kernel (10 Crates)

| Name | Kind | Responsibility |
|---|---|---|
| `kernel-ports` | Abstract Ports | Kernel-internal contracts only: `KernelIngressPort`, `KernelError`, and `KernelEffect`. Imports shared `ClockPort`, `CancelToken`, and `SystemTelemetryPort` from `contracts`. |
| `kernel-playback` | Pure Sync FSM | Pure `PlaybackSession` reducer, monotonic `PlaybackGen(u64)`, total derived `DisplayMode(session)`, DRM license round-trip fencing, `BACK` interception, and `WatchProgress` flush policy. |
| `kernel-device` | Pure Sync FSM | Hardware/settings coordinator for `UserPreferred` audio persistence, `OsEvent::AudioRouteLost` / `AudioRouteChanged` snapshot updates, `DisplayLost`/`DisplayReady` reapply, and Wave 2 radio/standby flows. |
| `kernel-catalog` | Pure Async Orch | Multi-provider catalog/EPG/search reads (`< 20 ms` FTS), pull-only SWR sync (`MediaProvider` -> `CatalogIngestPort`), `AssetControlPort::prefetch_assets`, and auth-step orchestration. |
| `kernel-health` | Pure Sync Policy | Evaluates `SystemTelemetryPort` snapshots (`ThrottleFlags`, `MemInfo`, thermal thresholds, watchdog cadence) into `HealthSnapshot`. |
| `kernel-eventbus` | Pure Async Pub/Sub | Monotonic `state_rev: u64` publisher with bounded per-client queues and lag-to-resync without stalling `ui-screen-tv`. |
| `kernel-router` | Pure Async Router | Dual-lane `CommandBus` (O(1) Fast Mutation Lane + cancellable Async Lane keyed by `PlaybackGen`) and sequential `EffectExecutor`. |
| `kernel` | Domain Facade | Composes `kernel-router`, `kernel-eventbus`, and coordinators behind `KernelIngressPort` + `KernelBuilder`. Zero `axum`/WS deps. |
| `kernel-transport-inproc` | Concrete Adapter | Zero-serialization in-process channel adapter implementing `KernelIngressPort` sessions for `ui-screen-tv`. |
| `kernel-transport-ws` | Concrete Adapter | Sole `axum` / `tokio-tungstenite` adapter serving `KernelProtocol v1`, `GET /health`, and `GET /api/v1/assets/{id}` (encoded bytes only; enforces `<= 160` char text and secret-pattern guard). |

### 2.7 Block 5 — UI (11 Crates / Packages)

| Name | Kind | Responsibility |
|---|---|---|
| `ui-ports` | Abstract Port | Pure TS headless ports: `KernelTransportPort`, `SceneSinkPort`, `ClockPort`, and `I18nCatalogPort`. Zero DOM/Node/QuickJS globals. |
| `ui-tokens` | Shared Pure Lib | Single source of design tokens (colors, spacing, typography) shared by `ui-kit-tv` A0 and `ui-remote-pwa`. |
| `ui-focus` | Shared Pure Lib | Deterministic 10-foot D-pad `FocusStateMachine` (2-pane Master-Detail Settings, Rail/Grid memory, `BackStack`, `Resolving`/`Playing` `BACK` dispatch). Provider-agnostic. |
| `ui-kernel-client` | Shared Pure Lib | `KernelProtocol v1` client over `KernelTransportPort`: `state_rev` monotonicity, `playback_gen` fencing, `Resync { since_rev }`, WS reconnect backoff, raw snapshot store. |
| `ui-viewmodels` | Shared Pure Lib | Pure stateless selectors (`HomeVM`..`SearchVM`) and exhaustive `UiError.code -> I18nKey` mapping. Zero transport or token coupling. |
| `ui-scene-ir` | Shared Pure Lib | Framework-agnostic (zero React) `SceneOp` schema, 34-key `StylePatch` + `[gpu/blur]` validator, Taffy Flexbox layout, `DejaVuSans` `Alpha8` atlas rasterizer, and `UiFrame` compiler. |
| `ui-react-host` | Shared Pure Lib (TV-only) | Thin `react-reconciler` host emitting `SceneOp` batches to `ui-scene-ir`. Isolates React dependency out of `ui-scene-ir`. |
| `ui-kit-tv` | Shared Pure Lib (TV-only) | TV-only 10-foot primitives (`A0: icons, atoms` -> `A1: composites, templates`) obeying 34-key `StylePatch` and `DejaVuSans`. |
| `ui-screen-tv` | Concrete App / Surface | Thin declarative TV screens + Rust host wiring `ui-kernel-client`, `ui-viewmodels`, `ui-focus`, `ui-kit-tv`, `ui-react-host`, `ui-scene-ir`, `AssetPixelReadPort`, and `DisplaySurfacePort`. |
| `ui-remote-pwa` | Concrete App / Surface | Thin touch mobile PWA bound to `ui-kernel-client` + `ui-viewmodels` + `ui-tokens` over WS. **Sole** package permitted to use CSS `backdrop-filter: blur()`. |
| `ui-simulator` | Concrete App / Surface | 1-to-1 PC simulator rendering the identical `ui-scene-ir` `UiFrame` (`DrawOp[]`) on Canvas2D/WebGL2 with bundled `DejaVuSans` and keyboard D-pad harness. |

### 2.8 Root Binary (1 Crate)

| Name | Kind | Responsibility |
|---|---|---|
| `app` | Composition Root | Instantiates concrete adapters (`http-reqwest`, `os-runtime`, `data-bundle`, `provider-*`, `kernel`, `ui-screen-tv`, transports), injects `Arc<dyn Port>` via constructors, runs startup/shutdown lifecycle, and contains zero business logic. |

---

## 3. Explicit Bottom-Up Wrapper Edges & Seam Contracts

### 3.1 OS Bottom-Up Wrapper Edges
- **`hal-bluetooth -> audio-bt` (bridged by `os-runtime`):** `hal-bluetooth` owns BlueZ/D-Bus and emits pure `BtEvent::A2dpReady` / `A2dpLost`. `os-runtime` maps those events into `BtEndpointEvent` for `audio-bt`. Neither crate depends on the other.
- **`hal-alsa -> audio-hdmi` and `audio-jack`:** Both concrete audio crates depend solely on `hal-alsa` for direct ALSA PCM and EDID/ELD access without `XDG_RUNTIME_DIR`.
- **`hal-drm-egl -> display-hdmi`:** `display-hdmi` depends solely on `hal-drm-egl`. `display` exposes only opaque `VideoInteropToken(Arc<dyn Any + Send + Sync>)` and carries zero raw C GL function pointers.

### 3.2 Single-Owner `AudioRouter` Fallback & Softvol Caching
- `audio::AudioRouter` is the **sole** owner of `< 100 ms` probe and emergency fallback switching.
- Canonical fallback chain:
  `UserPreferred -> Bluetooth -> HDMI -> Jack -> AudioOutputKind::Null`
- Video continues silently on `AudioOutputKind::Null` if every physical sink fails.
- On runtime failure, `os-runtime` hot-switches `player-mpv` and emits:
  - `OsEvent::AudioRouteLost { device_id, reason }`
  - `OsEvent::AudioRouteChanged { route, is_fallback: bool }`
- `kernel-device` only persists `UserPreferred`, updates `StateSnapshot`, and emits `Toast(AudioFallback)`. It MUST NOT emit a competing `OsSelectAudioDevice` on `AudioRouteLost`.
- When `vc4hdmi` ALSA exposes no hardware mixer, `hal-alsa` / `audio-hdmi` returns non-fatal `AudioError::NoHardwareMixer`. `AudioRouter` caches `(volume: u8, muted: bool)` in `Idle` and passes those values to `player-mpv` to apply `mpv` softvol immediately on `media_load` and live during `Playing`.
- `AudioDriverKind` and `AudioSinkSpec.device_spec` remain internal to `audio*` / `player-mpv` and MUST NOT enter `contracts`.

### 3.3 Canonical `UiFrame`, `DrawOp`, `TextureKey`, and `DisplaySurfacePort`
`contracts` defines one canonical rendering contract shared verbatim by `ui-scene-ir`, `ui-screen-tv`, `ui-simulator`, `compositor`, `display-hdmi`, and `display-sim`:

```rust
pub enum TextureKey {
    Asset { id: AssetId, variant: AssetVariant },
    GlyphAtlas(u32),
}

pub enum TextureFormat {
    Rgba8,
    Alpha8, // 4x smaller glyph atlases inside the 64 MiB Pi GPU LRU
}

pub struct ViewportSpec {
    pub width: u32,
    pub height: u32,
    pub surface_epoch: u64,
}

pub struct UiFrame {
    pub frame_id: u64,
    pub surface_epoch: u64,
    pub viewport: RectU32,
    pub dirty_rects: Vec<RectU32>,
    pub ops: Vec<DrawOp>, // Exactly 6 variants; NO GlyphRun, NO has_visible_osd
}

// 6 canonical DrawOp variants:
// Rect | LinearGradient | ShadowQuad | TexturedQuad { key, src_uv, dst, tint } | PushClip | PopClip
// ui-scene-ir lowers DejaVuSans glyphs to TexturedQuad referencing Alpha8 TextureKey::GlyphAtlas.

pub trait DisplaySurfacePort: Send + Sync {
    fn viewport(&self) -> ViewportSpec;
    fn upload_texture(
        &self,
        epoch: u64,
        key: TextureKey,
        w: u32,
        h: u32,
        fmt: TextureFormat,
        bytes: Bytes,
    ) -> Result<(), SurfaceError>;
    fn submit_ui_frame(&self, frame: UiFrame) -> Result<(), SurfaceError>;
}
```

- All `DisplaySurfacePort` methods take `&self` because it is a thread-safe `Send + Sync` mailbox handle.
- Texture uploads use zero-copy `Bytes`.
- OSD visibility is derived solely by `os-runtime` from `kernel`'s `DisplayMode`. `UiFrame` carries no `has_visible_osd` flag.

### 3.4 `SurfaceError::ContextReset { new_epoch }` Recovery Protocol
- `compositor` starts `surface_epoch` at `1` and increments it on every EGL/GLES 2.0 context recreation (`DisplayLost -> DisplayReady`).
- On hotplug recovery, `compositor` detaches `VideoRenderBridge`, clears the `64 MiB` GPU texture table, bumps `surface_epoch`, re-attaches `VideoRenderBridge`, and notifies `ui-screen-tv` and `kernel`.
- Stale uploads or frames fail fast with `SurfaceError::ContextReset { new_epoch }`.
- `ui-screen-tv` tracks `known_epoch` and `uploaded_keys`. On `ContextReset { new_epoch }`, it:
  1. Sets `known_epoch = new_epoch` and clears `uploaded_keys`.
  2. Re-uploads active `TextureKey::GlyphAtlas(_)` pages (`Alpha8`) from `ui-scene-ir`'s CPU atlas cache.
  3. Re-uploads visible `TextureKey::Asset { id, variant }` textures from `AssetPixelReadPort::get_rgba` (warm L1 RAM LRU).
  4. Re-submits the current `UiFrame` stamped with `surface_epoch = new_epoch`.

### 3.5 `CatalogIngestPort` & `AssetPipeline` Port Split
- `providers` remain 100% pull-only. `kernel-catalog` fetches batches from `MediaProvider` and passes them to `data-bundle` via:
  - `CatalogIngestPort::commit_catalog_batch(provider, scope, batch, freshness)`
  - `CatalogIngestPort::commit_epg_batch(provider, day_utc, batch, freshness)`
- `data-bundle` validates every `ImageRef` against `AssetAllowlistPort` (populated from `ProviderCapabilities.allowed_asset_hosts`) before committing atomically.
- The **only** direct runtime port `providers` consume from `data-bundle` is `ScopedSecretVault`.
- `AssetPipeline` exposes two separate traits so zero RGBA pixels cross `kernel`:
  - `AssetControlPort` (consumed by `kernel`): `prefetch_assets`, `get_encoded_bytes`, `subscribe_events`.
  - `AssetPixelReadPort` (consumed directly by `ui-screen-tv`): read-only `get_rgba(asset_id, variant)`.
- `UserStatePort::upsert_watch_progress(progress, flush)` uses `flush: false` for 10 s SD-card debouncing on periodic ticks and `flush: true` on `PAUSE`, `STOP`, `Ended`, and `Failed`.

### 3.6 `OsEvent::HardwareKey(KeyCode::Back)` in `Resolving` and `Playing`
- `kernel-router` and `kernel-playback` intercept `OsEvent::HardwareKey(KeyCode::Back)` in the Fast Mutation Lane (`< 5 ms`), covering both HDMI-CEC (`hal-cec`) and USB/IR/BT `evdev` remotes (`hal-input`):
  - `Playing { g }`: atomic `Idle` (`DisplayMode::UiOnly`) + `[PersistProgress(flush=true), OsStop(g), OsSetDisplayMode(UiOnly, None)]`.
  - `Resolving { g }`: atomic `Idle` (`DisplayMode::UiOnly`) + `Cancel(ct_g)`.
  - `Error { .. }`: `Idle` (`DisplayMode::UiOnly`).
  - `Idle`: forwarded unchanged as `KernelEvent::HardwareKey(KeyCode::Back)` to `ui-focus`'s `BackStack`.
- In `ui-focus`, `reduceFocus(state, key, tree, playbackPhase)` emits `Stop { expected_gen }` without popping `routeStack` whenever `playbackPhase !== 'Idle'` (explicitly including `Resolving`, even while `display_mode == UiOnly`).

### 3.7 DRM License Round-Trip & `PlaybackGen` Fencing
- `OsCommandPort` exposes `supported_drm_schemes(&self) -> Vec<DrmScheme>` and `MediaControlCmd::ProvideDrmLicense(DrmLicenseResponse)`.
- `kernel-playback` handles `Playing { g } + DrmChallenge(g, req)` by spawning `fetch_drm_license(g, req, ct)` and issuing `ProvideDrmLicense(g, resp)`, fenced by `PlaybackGen` and cancelled on `STOP`, `BACK`, or new `PLAY`.
- `AudioControl` commands (`SetVolume`, `SetMute`, `SelectDevice`) are exempt from `PlaybackGen` gating (not generation-fenced) and remain active in both `Idle` and `Playing`.

### 3.8 `VaultLocked` Without Token Wipe
- `vault-encfs` (Wave 1) auto-unlocks on boot using the `0600` keyfile.
- `vault-ram` (Wave 2) starts `Locked`.
- When `ScopedSecretVault` returns `VaultError::Locked`, `provider-auth::AuthCoordinator` maps it directly to `ProviderError::VaultLocked { provider }` **without** calling `TokenRefresher::refresh` and **without** deleting stored tokens.
- `kernel` maps `ProviderError::VaultLocked` to `KernelError::VaultLocked` -> `KernelErrorCode::VaultLocked` (`I18nKey::ErrorVaultLocked`), prompting owner unlock rather than provider re-login.

### 3.9 `MPV_EVENT_LOG_MESSAGE` Signed-URL Redaction
- `player-mpv` scrubs every `MPV_EVENT_LOG_MESSAGE` through a mandatory `redact_media_log(&str)` filter before forwarding to `tracing`.
- The filter strips `token=`, `sig=`, `key=`, `auth=`, `Authorization`, `Cookie`, and signed URL query strings.
- `OsEvent::Media(Error { session_id, code, detail })` MUST NOT contain raw `PlaySpec.media_uri` or request headers.

### 3.10 Strict `[gpu/blur]` Ban on TV
- `backdrop-filter`, `backdropFilter`, `filter: blur`, `blur(`, and multi-pass blur FBOs are **strictly forbidden** (lint + compile + runtime error) in `ui-scene-ir`, `ui-react-host`, `ui-kit-tv`, `ui-screen-tv`, and `ui-simulator`.
- `ui-remote-pwa` (running in a mobile browser DOM) is the **sole** package exempted from the `[gpu/blur]` ban.

---

## 4. Independent Seam Audit Resolution Record

Independent adversarial audits (`#118`–`#138`) reviewed all five domain decompositions against the canonical seam contracts (`#102`).

| Finding | Severity | Summary | Resolution | Status |
|---|---|---|---|---|
| `F1` | Critical | Split-brain audio fallback between `audio::AudioRouter` and `kernel-device` | `audio::AudioRouter` is the sole owner of fallback (`Preferred -> BT -> HDMI -> Jack -> Null`). `kernel-device` emits 0 competing `OsSelectAudioDevice` calls on `AudioRouteLost`. | Closed (`#124`, `#127`) |
| `F2` | Critical | `UiFrame`, `DrawOp`, and `TextureKey` divergence between UI and OS | Unified schema locked in `contracts` (finalized by `F2-delta`). | Closed (`#126`, `#127`, `#130`) |
| `F3` | Critical | GPU texture and glyph atlas wipe on `DisplayLost -> DisplayReady` | Added `surface_epoch: u64` and `SurfaceError::ContextReset { new_epoch }` re-upload protocol. | Closed (`#126`, `#127`) |
| `F4` | Critical | Cross-block contract placement (`MediaProvider` and ingest batches) | Deleted `provider-api`; moved `MediaProvider`, `ProviderRegistry`, `ProviderError`, and sync batch DTOs into `contracts` (finalized by `F4-delta`). | Closed (`#124`, `#125`, `#128`) |
| `F5` | Major | Over-fragmentation in Data (27 crates) | Consolidated to 15 crates: folded `*-mem`/`stub` into feature-gated parent modules, folded text normalization into `search::norm`, RAM LRU into `asset-pipeline`, FTS5 into `catalog-sqlite::fts5`. | Closed (`#128`) |
| `F6` | Major | Duplicate HTTP transport and SSRF stack | Promoted `http-port` (with `pub mod fake` and `SsrfBlocked`) to L0 and shared one `http-reqwest` crate wired in `app`. | Closed (`#125`, `#128`, `#135`) |
| `F7` | Major | Duplicate `ClockPort`/`CancelToken` and unowned `SystemTelemetryPort` | Consolidated all three into `contracts`; assigned Linux `SystemTelemetryPort` impl to `os-runtime`. | Closed (`#124`, `#127`, `#128`) |
| `F8` | Major | `BACK` during `Resolving` and missing `evdev` `BACK` interception | Widened Fast Lane to `OsEvent::HardwareKey(KeyCode::Back)`; `ui-focus` emits `Stop { expected_gen }` whenever `playbackPhase !== 'Idle'`. | Closed (`#124`, `#126`) |
| `F9` | Major | Leaky React dep in `ui-scene-ir` and raw C GL FFI in `display` | Extracted `ui-react-host` from `ui-scene-ir`; replaced raw `GlProcLoader` with opaque `VideoInteropToken` in `display`. | Closed (`#126`, `#127`) |
| `F10` | Major | `libmpv` log callback and signed-URL redaction gap | Mandated `redact_media_log` on `MPV_EVENT_LOG_MESSAGE`, banned raw URLs in `OsEvent::Media(Error)`, added canary test. | Closed (`#127`) |
| `F11` | Minor | Duplicated design tokens and `ui-state` god-package risk | Split `ui-state` into `ui-tokens`, `ui-kernel-client`, and `ui-viewmodels`. | Closed (`#126`) |
| `F12` | Minor | Mixerless `vc4hdmi` `Idle` softvol caching and `AudioSinkSpec` isolation | Added `AudioError::NoHardwareMixer` softvol caching in `Idle`; guarded `AudioDriverKind`/`device_spec` out of `contracts`. | Closed (`#127`) |
| `F13` | Minor | Stray DAG arrow in OS (`hal-bluetooth -> hal-cec`) and `VaultLocked` mapping | Fixed DAG (`hal-bluetooth -> contracts`); added `VaultLocked` error propagation without token wipe; documented Wave 1 keyfile auto-unlock. | Closed (`#124`, `#125`, `#127`, `#128`) |
| `F2-delta` | Critical | Parallel amendment mismatch on `DrawOp::GlyphRun`, `viewport`, `&self`/`Bytes`, `TextureKey` | Locked 6-variant `DrawOp` (glyphs lowered to `TexturedQuad` + `Alpha8`), `UiFrame.viewport`, `ViewportSpec`, `TextureKey::Asset { id, variant } \| GlyphAtlas(u32)`, and `&self` + `Bytes` on `DisplaySurfacePort`. | Closed (`#130`, `#136`, `#138`) |
| `F4-delta` | Minor | `CatalogIngestPort` method name (`commit_sync_batch` vs `commit_catalog_batch`) | Locked `CatalogIngestPort::{commit_catalog_batch, commit_epg_batch}` and `OsEvent::AudioRouteLost { device_id, reason }` + `AudioRouteChanged { route, is_fallback: bool }`. | Closed (`#130`, `#135`, `#137`) |

**Audit Outcome:** 0 open Critical findings, 0 open Major findings, 0 open Minor findings (`READY_FOR_OWNER`).

---

## 5. Six Executable Contract Test Suites (`ct-*`) & `ct-dag-guard` Rules

Land all six contract test suites in Phase 0 before parallel domain implementation. Every suite runs offline in `< 5 s` against deterministic fakes with zero Raspberry Pi hardware and zero real network access.

| Suite | Target Seams & Fakes | Mandatory Invariants |
|---|---|---|
| `ct-dag-guard` | `cargo metadata`, `dep-cruise`, AST/regex lint | Enforces all DAG and single-wrapper rules listed below. Fails CI on any violation. |
| `ct-kernel-os` | `OsCommandPort` + `FakeOs` / `FakeMpv` / `FakeAudioProbe` | Atomic `Playing -> UiOnly` (`0` video pixels on next vsync even under 500 ms hung `stop`); `PlaybackGen` fencing; DRM challenge/license round-trip; `AudioControl` in `Idle`; `AudioError::NoHardwareMixer` softvol caching; single-owner `Preferred -> BT -> HDMI -> Jack -> Null` fallback; `DisplayLost -> DisplayReady` mode reapply; `MPV_EVENT_LOG_MESSAGE` canary URL redaction. |
| `ct-kernel-providers` | `MediaProvider` + `http-port::fake` + `FakeScopedVault` | Generic `run_provider_compliance_suite::<P>()`: `< 50 ms` cancel abort; `0` canary secret leaks in logs/`Debug`/`Display`; singleflight `401` refresh + revocation; `vault_locked_propagates_without_wiping_tokens`; DRM fail-fast (`DrmUnsupported` before play); full `ProviderError` matrix; host-pinned auth and cross-host redirect header stripping. |
| `ct-kernel-data` | `DataReadPort`, `CatalogIngestPort`, `UserStatePort`, `AssetControlPort`, `AssetPixelReadPort`, `ScopedSecretVault` | 20k-row Cyrillic/Ukrainian FTS5 `< 20 ms` p99 under concurrent write; SWR + atomic tombstone rollback; `AssetPipeline` singleflight, refcount cancel, SSRF/redirect/allowlist guard, negative cache, hard RAM (`48 MiB`) and Disk (`256 MiB`) LRU caps; `ChaCha20-Poly1305` AEAD tamper detection; debounced (`flush=false`) vs immediate (`flush=true`) watch progress. |
| `ct-kernel-ui` | `KernelProtocol v1` + `FakeKernelTransport` | `ts-rs` golden JSON round-trip (Rust <-> TS); `state_rev` monotonicity and `playback_gen` fencing; dual-client (`ui-screen-tv` + `ui-remote-pwa`) identical snapshot truth; slow-client lag-to-resync; `OsEvent::HardwareKey(KeyCode::Back)` in `Resolving`, `Playing`, `Error`, and `Idle`; exhaustive `UiError.code -> I18nKey` map; `0` raw URLs/secrets in UI. |
| `ct-screen-os-assets` | `DisplaySurfacePort` + `AssetPixelReadPort` + `FocusStateMachine` + Mesa `llvmpipe` | `0` GL/DRM calls in `ui-screen-tv`; `VideoOnly -> 0` UI draw calls; `UiOnly -> 0` video pixels; `surface_epoch` `ContextReset` re-uploads 100% glyph atlases (`Alpha8`) and visible assets; static + runtime 34-key `StylePatch` and `DejaVuSans`-only guard; 6-screen `DrawOp` PNG parity (`SSIM >= 0.985`); direct RGBA read (`0` pixels through `kernel`). |

### Mandatory `ct-dag-guard` CI Rules
1. **Single-wrapper enforcement:**
   - `alsa` is permitted ONLY in `hal-alsa`.
   - BlueZ / D-Bus (`zbus`) is permitted ONLY in `hal-bluetooth`.
   - DRM / GBM / EGL / raw GL FFI is permitted ONLY in `hal-drm-egl` (and GL interop inside `player-mpv` / GL `display-sim`).
   - `rusqlite` is permitted ONLY in `sqlite-core`.
   - `reqwest` is permitted ONLY in `http-reqwest`.
   - `libmpv` is permitted ONLY in `player-mpv`.
   - `axum` / `tokio-tungstenite` is permitted ONLY in `kernel-transport-ws`.
   - `react-reconciler` is permitted ONLY in `ui-react-host`.
2. **Prefix-free naming:** Fails if any V2 crate or package name carries a `zephyr-` prefix.
3. **Zero cycles & zero inter-block edges:** Every domain block depends only on L0 (`contracts`, `http-port`). Only `app` depends on all five blocks.
4. **Pure core isolation:** `contracts`, `kernel-playback`, `kernel-device`, `kernel-health`, `ui-ports`, `ui-tokens`, `ui-focus`, `ui-viewmodels`, and `ui-scene-ir` MUST have zero I/O, network, DB, or OS FFI dependencies.
5. **Contract hygiene:** `AudioDriverKind` and `AudioSinkSpec.device_spec` MUST NOT enter `contracts`.
6. **`[gpu/blur]` TV ban:** Fails on `backdrop-filter`, `backdropFilter`, `filter: blur`, or `blur(` in `ui-scene-ir`, `ui-react-host`, `ui-kit-tv`, `ui-screen-tv`, and `ui-simulator`. Explicitly exempts `ui-remote-pwa`.

---

## 6. Wave 1 (Pi MVP) vs Wave 2 (Deferred) Roadmap & Delivery Order

### 6.1 Delivery Phases

```mermaid
flowchart LR
    P0["Phase 0: Contracts & Guards<br/>contracts, http-port, ts-rs,<br/>ct-* suites, ct-dag-guard"]
    P1["Phase 1: Parallel Wave 1 Domains<br/>OS | Data | Providers | Kernel | UI<br/>(against deterministic fakes)"]
    P2["Phase 2: Integration & Pi MVP<br/>app Composition Root, E2E parity,<br/>Pi 3B+ systemd smoke suite"]

    P0 --> P1 --> P2
```

- **Phase 0 (Foundation):** Land L0 (`contracts`, `http-port`, `http-reqwest`), `ts-rs` golden schema exports, `provider-mock`, `provider-testkit`, all six `ct-*` suites, and `ct-dag-guard` CI rules.
- **Phase 1 (Parallel Implementation):** Build all five domain blocks in parallel against L0 contracts and fakes. Each block merges only when its `ct-*` suite passes in `< 5 s` and `ct-dag-guard` is green.
- **Phase 2 (Assembly & Hardware Verification):** Wire all concrete crates in `app`, run 6-screen `ui-simulator` vs `display-sim` PNG parity (`SSIM >= 0.985`), and execute standalone Pi 3B+ `--smoke` binaries under the headless `systemd` user.

### 6.2 Wave 1 (Pi 3B+ MVP)

| Domain | Wave 1 Scope |
|---|---|
| **L0** | `contracts`, `http-port` (`+fake`), `http-reqwest` |
| **OS** | `hal-alsa`, `hal-drm-egl`, `hal-cec`, `hal-input`, `hal-wifi` (read-only `NetworkStatus`), `audio`, `audio-hdmi`, `audio-jack`, `display`, `display-hdmi`, `display-sim`, `player-mpv`, `compositor`, `os-runtime` (minimal `SystemTelemetryPort` stub) |
| **Data** | `sqlite-core`, `search` (`+norm, mem`), `catalog` (`+mem`), `catalog-sqlite` (`+fts5`), `userstate` (`+mem`), `userstate-sqlite`, `vault` (`+mem`), `vault-encfs` (`0600` keyfile auto-unlock), `blob-cache` (`+mem`), `blob-disk`, `imgdec` (`+stub`), `imgdec-cpu`, `asset-pipeline` (`+ram_lru`), `data-bundle` |
| **Providers** | `provider-auth`, `provider-stream`, `provider-registry`, `provider-mock`, `provider-testkit`, `provider-sweettv` (bearer/refresh auth, Live TV/VOD/EPG, clear HLS/DASH, Widevine fail-fast), `provider-youtube` (InnerTube browse/search + `/player` `<= 720p` H.264) |
| **Kernel** | `kernel-ports`, `kernel-playback`, `kernel-device` (`UserPreferred` audio, `AudioRouteLost` snapshot, `DisplayLost`/`DisplayReady` reapply, `Idle` volume/mute), `kernel-catalog`, `kernel-eventbus`, `kernel-router`, `kernel`, `kernel-transport-inproc`, `kernel-transport-ws` (`KernelProtocol v1`, `/health`, `/api/v1/assets/{id}`) |
| **UI** | `ui-ports`, `ui-tokens`, `ui-focus`, `ui-kernel-client`, `ui-viewmodels`, `ui-scene-ir`, `ui-react-host`, `ui-kit-tv`, `ui-screen-tv` (6 canonical screens: `Home`, `Channels`, `Movies`, `Detail`, `Settings`, `PlayerOsd`), `ui-remote-pwa` (MVP D-pad, Now Playing, Browse/EPG, Volume/Mute), `ui-simulator` |
| **Root** | `app` |

### 6.3 Wave 2 (Deferred Post-MVP)

Zero breaking changes to Wave 1 L0 contracts are required for Wave 2:

- **OS:** `hal-bluetooth` (BlueZ D-Bus scan/pair/connect), `audio-bt` (A2DP sink plugging into `AudioRouter`), active `hal-wifi` provisioning + AP hotspot fallback, `hal-cec` vendor quirks / ARC volume, Linux `vcgencmd`/`/proc`/`sd_notify` `SystemTelemetryPort` backend in `os-runtime`.
- **Data:** `vault-ram` (mlocked RAM-only vault surfacing `VaultError::Locked`), optional ARM NEON image downscaler, paginated watch-history analytics, L2 WebP re-encoding, and background `PRAGMA incremental_vacuum`.
- **Providers:** `provider-sweettv` QR/device-code auth, timeshift/catch-up, and Widevine `fetch_drm_license` proxy (when Pi CDM lands); `provider-youtube` OAuth2 device-code sign-in, Data API v3 fallback, and JS signature deciphering; multi-account support.
- **Kernel:** `kernel-device` interactive Wi-Fi/BT pairing UI flows, multi-`DisplayOutput` resolution/refresh switcher, idle CEC standby timer; `kernel-health` active thermal/under-voltage alerts; `kernel-transport-ws` binary touch-delta (`0x01`) and live preview mirror (`0x02`).
- **UI:** `ui-scene-ir` incremental dirty-rect clipping, spring/keyframe transitions, extended Unicode/RTL glyph fallback; `ui-remote-pwa` trackpad acceleration, offline shell caching, deep links, rich Settings/onboarding; `ui-simulator` component gallery, `DrawOp`/dirty-rect heat-map, and visual diff viewer.
