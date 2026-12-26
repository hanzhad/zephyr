# Zephyr V2 Hardware Acceptance Checklist

**Status:** Open (Pending V2 Wave 1 Pi 3B+ Verification)
**Target Host:** `media@192.168.1.14` (Raspberry Pi 3B+, VideoCore IV, headless `systemd` user `zephyr`)
**Companion Spec:** [ARCHITECTURE_V2.md](./ARCHITECTURE_V2.md) | [PI_DEPLOY_RUNBOOK.md](./PI_DEPLOY_RUNBOOK.md)

---

## 1. Known V1 Pi Defects (Tracked Until Closed by V2)

These two defects remain **OPEN** until verified fixed on physical Raspberry Pi 3B+ hardware running Zephyr V2.

| ID | V1 Defect | Root Cause in V1 | V2 Architectural Fix | Verification Status |
|---|---|---|---|---|
| `V1-DEF-01` | Stuck video frame on HDMI after pressing `BACK` from a movie | Compositor/player stop path did not atomically switch scanout to `UiOnly` before `mpv` teardown finished | `kernel-router` Fast Mutation Lane intercepts `OsEvent::HardwareKey(KeyCode::Back)` in `< 5 ms`; `compositor` atomically clears and skips the video pass on the next vsync (`UiOnly`) even if `mpv.stop` hangs | **OPEN** (close via Check `HA-01`) |
| `V1-DEF-02` | No HDMI audio under headless `systemd` user `zephyr` (`[ao/alsa] Playback open error: Host is down`) | Relied on user-session audio socket / `XDG_RUNTIME_DIR` unavailable under headless `systemd` | Direct ALSA PCM + EDID/ELD probe inside `hal-alsa` / `audio-hdmi` with zero `XDG_RUNTIME_DIR` dependency; single-owner `AudioRouter` fallback (`Preferred -> BT -> HDMI -> Jack -> Null`) | **OPEN** (close via Check `HA-02`) |

---

## 2. Physical Hardware Acceptance Checks

A passing `/health` HTTP response is **NOT** sufficient for acceptance. Every check below must be verified on physical Raspberry Pi 3B+ hardware.

### `HA-01` — Visual HDMI Clean UI After `BACK` From Movie *(Closes `V1-DEF-01`)*
- **Procedure:** Start a VOD movie. Wait for active video playback (`VideoOnly` / `VideoWithOsd`). Press `BACK` on the TV remote (HDMI-CEC or USB/IR `evdev`) and separately from the Phone Remote (`http://192.168.1.14:8080`).
- **Pass criteria:**
  - HDMI display shows the clean UI immediately on the next vsync.
  - Zero stuck or frozen video frames remain on HDMI scanout.
  - `BackStack` restores focus to the exact originating movie card.
  - Repeat `BACK` during `Resolving` (before video appears): resolve cancels and no delayed video starts.

### `HA-02` — Real HDMI Audio Under `systemd` User `zephyr` & Fallback *(Closes `V1-DEF-02`)*
- **Procedure:**
  1. Run standalone `audio-hdmi --smoke` under `systemd` user `zephyr`.
  2. Play real VOD/Live audio over HDMI (`vc4hdmi` / `bcm2835 HDMI`).
  3. Test volume and mute in both `Idle` and `Playing` (verifying `AudioError::NoHardwareMixer` softvol caching when mixerless).
  4. Verify fallback to 3.5 mm analog jack (`audio-jack`) when HDMI sink is unavailable.
  5. *(Wave 2)* Connect a Bluetooth A2DP sink (`hal-bluetooth` + `audio-bt`), play audio, then power off the speaker to verify automatic fallback (`BT -> HDMI -> Jack -> Null`) without stopping video.
- **Pass criteria:**
  - Clear audible sound from HDMI and 3.5 mm jack.
  - Zero `[ao/alsa] Playback open error: Host is down` lines in logs.
  - Volume/mute changes in `Idle` take effect immediately on `PLAY`.
  - Video continues silently if all physical audio sinks fail (`AudioOutputKind::Null`).

### `HA-03` — Rapid Multi-Source Playback Switching at Real-Time Speed
- **Procedure:** Perform rapid sequential switches:
  `Movie A -> Movie B -> Live Channel -> YouTube -> Movie C`
  without waiting for intermediate buffering to settle.
- **Pass criteria:**
  - Final active stream is `Movie C` at 100% real-time speed.
  - Zero black screen hangs.
  - Zero FPS drops or residual audio/video from superseded generations (`PlaybackGen` fencing).
  - Zero stale error toasts from cancelled resolves.

### `HA-04` — Warm Local Cyrillic / Ukrainian Search Latency Over LAN
- **Procedure:** After catalog sync completes, issue Cyrillic and Ukrainian prefix searches (including `ё`/`е`, `ї`/`і`, `є`/`е` folding) from the Phone Remote over LAN.
- **Pass criteria:**
  - Warm end-to-end search response completes in `< 200 ms` over LAN (backed by `< 20 ms` p99 local SQLite FTS5 query).
  - Ranking prioritizes exact title matches before original title and description matches.

### `HA-05` — Widevine-Without-CDM Fail-Fast & YouTube Livestream HLS
- **Procedure:**
  1. Select a Widevine-protected stream on a Pi without a local CDM.
  2. Select an active YouTube livestream exposing `hlsManifestUrl`.
- **Pass criteria:**
  - Widevine stream fails fast immediately with `DrmUnsupported` (localized toast/error card via `I18nKey`). Zero black screen hang and zero playback lockup.
  - YouTube livestream HLS (`hlsManifestUrl`) plays smoothly with audio and responds cleanly to `BACK`.

### `HA-06` — Visual Budget & Secret Hygiene Spot Check
- **Procedure:** Inspect TV UI rendering across all 6 screens (`Home`, `Channels`, `Movies`, `Detail`, `Settings`, `PlayerOsd`) and grep runtime logs after playback and error paths.
- **Pass criteria:**
  - No corner clock appears inside the video player.
  - Zero blur glitches or FBO stalls on TV (`[gpu/blur]` ban honored; `DejaVuSans` legible).
  - Zero raw tokens, auth headers, or signed playback URLs appear in `journalctl` / `tracing` logs (`MPV_EVENT_LOG_MESSAGE` redaction active).

---

## 3. Sign-Off Record

| Check | Result | Date / Commit | Notes |
|---|---|---|---|
| `HA-01` (HDMI `BACK` clean UI) | Pending | — | Closes `V1-DEF-01` |
| `HA-02` (HDMI / Jack audio; Wave 2 BT) | Pending | — | Closes `V1-DEF-02` |
| `HA-03` (Rapid A->B->Ch->YT->C switch) | Pending | — | — |
| `HA-04` (Cyrillic/Ukrainian search `< 200 ms`) | Pending | — | — |
| `HA-05` (Widevine fail-fast & YT HLS) | Pending | — | — |
| `HA-06` (Visual budget & log redaction) | Pending | — | — |
