# tvos-client

TypeScript monorepo for the `1080p` TV shell, Phone Remote PWA, custom React reconciler, and browser simulator.

## Architectural Principles

1. **Pure Reconciler (`packages/reconciler`):**
   - Keep `packages/reconciler` strictly provider-agnostic (`<View>`, `<Text>`, `<Image>`, Flexbox layout, batched `flushOps`, QuickJS FFI and HTML5 `<canvas>` backends).
   - Never introduce provider or legacy media-center names (`sweet`, `sweettv`, `youtube`, `ytkeys`, `hdrezka`, `kodi`) into `packages/reconciler/src/`.
2. **Zero-Dependency Protocol (`packages/protocol`):**
   - Keep `packages/protocol` free of runtime npm dependencies (`0` dependencies in `package.json`).
   - Share raw domain facts (`PLAYER_STATE`, `EPG_SLICE`, `WELCOME`, `COMMAND_ERROR`, binary `0x01`/`0x02`) without pre-formatted UI strings from the core.
3. **Apps & Simulator (`apps/tv-shell`, `apps/phone-remote`, `apps/simulator`):**
   - Keep both `tv-shell` and `phone-remote` runnable via `npm run dev` (`?demo=1`) and connectable to live `tvos-core` via `?host=<addr>` without code changes.

## Verification

```bash
npm run typecheck
npm run build
npm test
```
