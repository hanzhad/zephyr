# App Authoring Guide: Build a TV OS App in 15 Minutes

This guide explains how to build a new provider app on top of `@tvos/ui-kit`. Follow these steps to inherit the Hybrid A+C visual system, `< 16 ms` D-pad navigation, and Settle-to-Render performance automatically.

> **Related Specs:** Read `docs/design-system-contract.md` for visual rules and `docs/caching-network-input.md` for SWR caching and `requestId` correlation.

---

## 1. Choose a Template

Every provider screen maps to one of four `@tvos/ui-kit` templates. Do not hand-build custom rails, grids, or bordered containers.

| Content Type | Template | Visual Mode | Card Geometry |
| :--- | :--- | :--- | :--- |
| Movies, Series, Shows, VOD Catalogs | `VodCinemaTemplate` | Option A (`#0B0D11`, full-bleed `HeroBanner`) | 5-column `2:3` `PosterCard` |
| Video Feeds, Channels, Playlists, Streams | `VideoStreamsTemplate` | Option A (`#0B0D11`, clean header/profile) | `16:9` `VideoCard` |
| Live TV Channels, EPG Timeline, DVR Archive | `TvArchiveTemplate` | Option C (`#0E1117`, split channel + timeline) | Compact channel rows + EPG list |
| App or System Preferences | `SettingsSplitList` | Option C (`#0E1117`, 2-column split) | Left category rail + right vertical list |

---

## 2. Wire Focus, Collapsible Rail & `scrollRow` Clamping

1. **Collapse the rail automatically:** Pass `railCollapsed={focus.zone !== 'my_app_rail'}` (or let the template derive collapse from `focusedRailIndex === null`). The rail stays at `80 px` icon-only while browsing content and expands to `260 px` when focused.
2. **Reset `scrollRow` on filter/section change:** Set `scrollRow = 0` whenever the user switches section, filter chip, sort order, or search query. All `@tvos/ui-kit` templates also clamp `scrollRow` defensively so shorter lists never render blank.
3. **Preserve focus across SWR updates:** Anchor grid focus by stable `item.id` when silent background updates arrive.
4. **Never add nested borders:** Pass plain item data into templates or use `PosterCard` / `VideoCard` / `FocusFrame` directly.

---

## 3. Wire Settle-to-Render (`settling` + `SkeletonGrid`)

To protect the Raspberry Pi 3B+ CPU and `32 MB` decoded-image LRU cache during rapid D-pad navigation:

1. **Move focus at `0 ms`:** Update `focusedRailIndex` or `focusedChipIndex` synchronously on keypress.
2. **Enter `settling` immediately:** Set `settling = true` during rail or chip traversal and start a `280 ms` timer (`NAV_SETTLE_DEBOUNCE_MS = 280`).
3. **Emit zero intermediate work:** Do not dispatch `LOAD_CATALOG` while moving. Because `settling={true}` is passed to the template, `@tvos/ui-kit` renders `SkeletonHero` and `SkeletonGrid` with **zero `<Image>` mounts**.
4. **Commit once on settle or explicit action:** When the `280 ms` timer fires — or immediately (`0 ms`) on `OK`/`Enter`, `Right` from the rail, or `Down` from chips — clear `settling`, check your client SWR cache, or dispatch a single `LOAD_CATALOG` with a monotonic `requestId`.
5. **Separate loading from empty:** Templates automatically show skeletons while `settling || (loading && items.length === 0)` and show `emptyState` only when `!settling && !loading && items.length === 0`.

---

## 4. Minimal Copy-Pasteable App Example

```tsx
import type { ReactElement } from 'react';
import {
  VodCinemaTemplate,
  type FilterChipItem,
  type NavigationRailItem,
  type VodCinemaItem,
} from '@tvos/ui-kit';

const RAIL_ITEMS: readonly NavigationRailItem[] = [
  { id: 'movies', label: 'Movies', icon: 'film' },
  { id: 'series', label: 'Series', icon: 'tv' },
  { id: 'saved', label: 'Saved', icon: 'star' },
];

export interface MyCinemaAppProps {
  activeSection: string;
  focusedZone: 'rail' | 'chips' | 'grid';
  focusedIndex: number;
  activeChipId: string;
  chips: readonly FilterChipItem[];
  items: readonly VodCinemaItem[];
  scrollRow: number;
  loading: boolean;
  settling: boolean;
}

export function MyCinemaApp({
  activeSection,
  focusedZone,
  focusedIndex,
  activeChipId,
  chips,
  items,
  scrollRow,
  loading,
  settling,
}: MyCinemaAppProps): ReactElement {
  const focusedItem =
    focusedZone === 'grid' ? items[focusedIndex] ?? items[0] : items[0];

  return (
    <VodCinemaTemplate
      railTitle="Cinema"
      railItems={RAIL_ITEMS}
      activeRailId={activeSection}
      focusedRailIndex={focusedZone === 'rail' ? focusedIndex : null}
      hero={
        focusedItem
          ? {
              title: focusedItem.title,
              synopsis: focusedItem.description,
              metaText: focusedItem.metaText,
              imageUri: focusedItem.bannerUri ?? focusedItem.posterUri,
            }
          : undefined
      }
      chips={chips}
      activeChipId={activeChipId}
      focusedChipIndex={focusedZone === 'chips' ? focusedIndex : null}
      items={items}
      focusedItemIndex={focusedZone === 'grid' ? focusedIndex : null}
      scrollRow={scrollRow}
      loading={loading}
      settling={settling}
      emptyState={{
        title: 'Nothing here yet',
        subtitle: 'Try another category or check back later.',
      }}
    />
  );
}
```

---

## 5. Pre-Merge Checklist for New Apps

- [ ] Uses `@tvos/ui-kit` templates and tokens only (no hardcoded hex colors or nested borders).
- [ ] Keeps `@tvos/ui-kit` and `@tvos/reconciler` strictly provider-agnostic (`purity.test.ts` passes).
- [ ] Passes `settling` and `loading` into the template so rapid D-pad traversal mounts `0` intermediate `<Image>` nodes.
- [ ] Resets `scrollRow = 0` on section/chip/sort changes and validates monotonic `requestId` on incoming slices.
- [ ] Passes `npm.cmd run typecheck`, `npm.cmd run build`, and `npm.cmd test`.
