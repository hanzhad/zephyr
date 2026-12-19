# tvos-core

Lightweight TV OS core daemon, media pipeline, scenegraph renderer, and segregated service apps.

## Architectural Principles

1. **Pure Core (`crates/tvos-store`, `crates/tvos-player`, `crates/tvos-scene`, `crates/tvos-arbiter`, `crates/tvos-plugins`, `crates/tvos-server`):**
   - Keep pure core crates free of service, provider, and legacy media-center names (`sweet`, `sweettv`, `youtube`, `ytkeys`, `hdrezka`, `kodi`, `netflix`, `jellyfin`, `plex`).
   - Maintain only generic domain engines, storage primitives (`RamStore`, `StateStore`, `QuickResumeStore`), playback controllers (`DvrPlayerController`, `MpvEngine`, `DrmVideoPlane`), scenegraph rendering (`QuickJsHost`, `Taffy`, `FemtoVG`), and transport servers.
   - Never depend on any `tvos-app-*` crate inside a pure core crate `Cargo.toml`.
   - Verify core purity with `cargo test -p tvos-core --test core_purity`.
2. **Protocol Boundary (`crates/tvos-protocol`):**
   - Keep `tvos-protocol` a zero-runtime-logic wire contract shared with `tvos-client`.
   - Expose helper methods (`SourceApp::as_str`, `SourceApp::default_tv`, `ContentSource::default_app`) so pure core crates never match on provider enum variants directly.
3. **Segregated Apps (`apps/<name>/`):**
   - Each app crate (`apps/sweettv`, `apps/youtube`, `apps/onboarding`, `apps/miracast`) owns one provider or service domain, including its own store, link parser, API client, and service adapter.
   - Never depend on sibling `tvos-app-*` crates in `apps/<name>/Cargo.toml`.
   - Remove or add an app by deleting or adding its folder under `apps/` and its wiring in the composition root (`crates/tvos-core`), without editing pure core crates.
4. **Composition Root (`crates/tvos-core`):**
   - Wire pure core engines and segregated `apps/*` crates only inside `crates/tvos-core` (`runtime.rs`, `seed.rs`).
   - Keep hardware/device targets selectable (`--headless` vs `--drm /dev/dri/card0`) so local emulation and live HDMI share one binary.

## Verification

Run these commands inside WSL2 / Linux before opening a pull request:

```bash
cargo check --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo test -p tvos-core --test core_purity
cargo test --workspace
```

## Commits & Prose

- Use Conventional Commits (`feat(...)`, `fix(...)`, `refactor(...)`, `docs(...)`, `chore(...)`).
- Keep documentation, comments, and commit messages in controlled technical prose (one idea per sentence, active voice).
