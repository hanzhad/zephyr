# Zephyr

Lightweight open-source TV OS built with a Rust core (`core/`) and a TypeScript/React client (`client/`). Targets `1080p @ 60 FPS` inside a `1 GB` RAM budget (such as Raspberry Pi 3B+).

## Repository Layout

- `core/` — Rust daemon (`tvos-core`), shared protocol (`tvos-protocol`), HTTP/WebSocket server & image cache proxy (`tvos-server`), SQLite WAL store, and provider apps (`apps/sweettv`, `apps/youtube`).
- `client/` — TypeScript/React monorepo:
  - `packages/ui-kit` — Pure, provider-agnostic 10-foot UI kit (vector icons, brand marks, scannable QR primitive, borderless templates, skeletons).
  - `packages/reconciler` — Custom `react-reconciler` targeting Canvas / native scene graphs.
  - `packages/protocol` — Shared protocol types and localization.
  - `apps/tv-shell` — TV OS shell (Home, Settings, OSD, SWEET.TV, YouTube) bundled for QuickJS.
  - `apps/phone-remote` — Mobile companion PWA remote (`390×844` thumb-zone layout, EPG, timeshift).
  - `apps/simulator` — Live split TV + Phone Remote simulator and Component Gallery.

## Documentation

- [Caching, Network & Input (Core)](core/docs/caching-network-input.md)
- [Caching, Network & Input (Client)](client/docs/caching-network-input.md)
- [Design System Contract](client/docs/design-system-contract.md)
- [App Authoring Guide](client/docs/app-authoring-guide.md)

## Quick Start

### Client (`client/`)

```bash
cd client
npm install
npm run typecheck
npm run build
npm test
```

### Core (`core/`)

```bash
cd core
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
