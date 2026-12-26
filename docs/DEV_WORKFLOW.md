# Zephyr V2 Development Workflow

**Status:** Approved for Implementation (`READY_FOR_OWNER`)
**Companion Spec:** [ARCHITECTURE_V2.md](./ARCHITECTURE_V2.md)

---

## 1. Two Independent Parallel Development Streams

Zephyr V2 separates work into two independent streams connected only through L0 contracts (`contracts` and `ts-rs` schemas in `@zephyr/contracts-ts`).

### 1.1 Stream A: UI (`ui-*`)
- Runs entirely on a PC inside `ui-simulator` (with `FakeKernelTransport` or local `provider-mock`).
- Requires **zero** Raspberry Pi hardware, **zero** ALSA/DRM/EGL drivers, and **zero** real provider credentials.
- Covers `ui-ports`, `ui-tokens`, `ui-focus`, `ui-kernel-client`, `ui-viewmodels`, `ui-scene-ir`, `ui-react-host`, `ui-kit-tv`, `ui-screen-tv`, `ui-remote-pwa`, and `ui-simulator`.
- Verified continuously via Vitest unit tests, `[gpu/blur]` lint checks, and `ui-simulator` vs `display-sim` PNG parity (`SSIM >= 0.985`).

### 1.2 Stream B: Backend & OS (`hal-*`, `audio*`, `display*`, `data-*`, `provider-*`, `kernel-*`, `app`)
- Runs entirely inside isolated `agent-devcontainers-orchestrator` container slots.
- Uses offline deterministic fakes (`FakeOs`, `FakeMpv`, `FakeAudioProbe`, `http-port::fake`, `provider-mock`, feature-gated `mem`/`stub` stores).
- Requires **zero** real network traffic and **zero** Raspberry Pi hardware for unit and contract verification.
- Cross-compiles `arm64` release binaries via the cached Docker builder before hardware smoke checks.

---

## 2. Isolation-First Verification

Never jump straight to full-stack integration or blind debugging on the Raspberry Pi. Follow a strict three-tier verification ladder.

### Tier 1: `< 5 s` Offline Contract & Unit Tests (Required Before Every Merge)
- All six executable contract suites MUST pass offline in `< 5 s`:
  - `ct-dag-guard`
  - `ct-kernel-os`
  - `ct-kernel-providers`
  - `ct-kernel-data`
  - `ct-kernel-ui`
  - `ct-screen-os-assets`
- Pure core crates (`kernel-playback`, `kernel-device`, `kernel-health`, `ui-focus`, `ui-viewmodels`, `ui-scene-ir`) run deterministic unit and property tests with injected `ClockPort` and `CancelToken`.
- Multi-implementation ports (`catalog`, `search`, `userstate`, `vault`, `blob-cache`, `audio`, `display`, `provider-*`) run their shared generic compliance suite against both in-memory fakes and concrete adapters.

### Tier 2: Standalone Per-Library Pi Hardware Smoke Binaries
Before integrating a hardware crate into `app`, verify its standalone `--smoke` binary under the headless `systemd` user `zephyr` on Raspberry Pi 3B+:
- `audio-hdmi --smoke`: open ALSA PCM, play a 200 ms 440 Hz tone, confirm `0` `Host is down` errors.
- `audio-jack --smoke`: open 3.5 mm analog ALSA PCM, play a 200 ms 440 Hz tone.
- `hal-drm-egl --smoke` / `display-hdmi --smoke`: open `/dev/dri/card0`, render 60 `UiOnly` frames, verify vsync timing and clean DRM release.
- `hal-cec --smoke`, `hal-wifi --smoke`, `hal-input --smoke`: non-destructive probes of `/dev/cec0`, network interfaces, and `/dev/input/event*`.
- `compositor` + `player-mpv --smoke`: cycle `UiOnly -> VideoOnly -> VideoWithOsd -> UiOnly` on a local H.264 clip and confirm `0` residual video pixels on scanout.
- Wave 2: `hal-bluetooth --smoke` + `audio-bt --smoke`: connect test A2DP sink, play tone, trigger disconnect, confirm `A2dpLost` fallback.

### Tier 3: Full-Stack Integration & Hardware Acceptance
- Only after Tier 1 and Tier 2 are green, deploy `app` using [PI_DEPLOY_RUNBOOK.md](./PI_DEPLOY_RUNBOOK.md) and execute [HARDWARE_ACCEPTANCE.md](./HARDWARE_ACCEPTANCE.md).

---

## 3. Zero Blind Hotfixes

- Do NOT apply speculative fixes to production code without a reproducing regression test.
- When a bug is discovered (in CI, simulator, or on Raspberry Pi):
  1. Write a failing deterministic test (or contract test assertion) that reproduces the exact fault.
  2. Verify the test fails for the expected reason.
  3. Implement the minimal fix inside the owning micro-library.
  4. Re-run the full relevant `ct-*` suite and `ct-dag-guard`.
- Preserve `[test-writer]` test assertions intact during implementation. Never delete, weaken, or skip failing tests.

---

## 4. Vertical-Slice PR Rules & Structural Enforcement

### 4.1 Vertical-Slice Pull Requests
- Scope each pull request to **one cohesive domain slice**.
- Land shared L0 contracts (`contracts`, `http-port`) and `ct-*` tests before consumer migrations.
- Run parallel slices only when their touched files and runtime contracts are completely disjoint.
- Keep pull requests within diff budgets (`diff-budget`):
  - Production code: `<= 600` lines / `<= 49152` bytes
  - Test code: `<= 1500` lines / `<= 122880` bytes
  - Zero bucket (docs, lockfiles, fixtures): `<= 2097152` bytes
- Split oversized work into sequential slices rather than requesting budget overrides.

### 4.2 Constructor Injection, `Cargo.toml`, and `ct-dag-guard`
- Wire all dependencies via manual Constructor Injection (`Arc<dyn Port>` via `new(...)`). Do NOT add a DI container framework (such as `shaku`).
- Enforce single-wrapper boundaries in `Cargo.toml` and verify automatically in CI via `ct-dag-guard`:
  - `alsa` -> `hal-alsa` only
  - BlueZ / D-Bus -> `hal-bluetooth` only
  - DRM / GBM / EGL -> `hal-drm-egl` only
  - `rusqlite` -> `sqlite-core` only
  - `reqwest` -> `http-reqwest` only
  - `libmpv` -> `player-mpv` only
  - `axum` / `tokio-tungstenite` -> `kernel-transport-ws` only
  - `react-reconciler` -> `ui-react-host` only
- Enforce prefix-free naming (no `zephyr-` prefix on any V2 crate or package) and zero inter-block compile-time edges.

### 4.3 `docs/` as the Single Source of Truth
- Keep all architecture decisions, UI/UX rules, workflow policies, deploy procedures, and hardware acceptance criteria in `docs/`.
- Do NOT leave binding requirements only in chat messages or swarm board posts.
- Update the matching `docs/*.md` file in the same slice whenever a contract, invariant, or operational procedure changes.
