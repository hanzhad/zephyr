/**
 * Pure, deterministic view-model selectors for v2 UI surfaces.
 *
 * Strictly zero side effects, zero system/wall-clock reads, and zero legacy
 * tokens or CSS blur directives.
 */

import type {
  AudioRoute,
  AudioSnapshot,
  CoreEvent,
  MediaItem,
  MediaKind,
  PlaybackPhase,
  PlaybackSnapshot,
} from "../../contracts-ts/src/index.ts";

export interface PlayerViewModel {
  phase: PlaybackPhase;
  gen: number;
  media_id: string | null;
  title: string | null;
  position_sec: number;
  duration_sec: number | null;
}

export interface AudioViewModel {
  active_route: AudioRoute;
  volume_pct: number;
  muted: boolean;
  is_fallback: boolean;
  show_fallback_toast: boolean;
  fallback_message: string | null;
}

export interface CatalogFilter {
  kind?: MediaKind;
  category?: string;
  query?: string;
}

export interface CatalogViewModel {
  items: MediaItem[];
  groups: Record<string, MediaItem[]>;
  total: number;
}

const UNCATEGORIZED = "Uncategorized";

export function selectPlayerViewModel(
  snapshot: PlaybackSnapshot,
  mediaItem?: MediaItem | null,
): PlayerViewModel {
  const matchedItem =
    mediaItem != null &&
    snapshot.media_id !== null &&
    mediaItem.id === snapshot.media_id
      ? mediaItem
      : null;

  return {
    phase: snapshot.phase,
    gen: snapshot.gen,
    media_id: snapshot.media_id,
    title: matchedItem ? matchedItem.title : null,
    position_sec: snapshot.position_sec,
    duration_sec: matchedItem ? matchedItem.duration_sec : null,
  };
}

export function selectAudioViewModel(
  snapshot: AudioSnapshot,
  events: readonly CoreEvent[] = [],
): AudioViewModel {
  let fallbackMessage: string | null = null;
  for (let i = events.length - 1; i >= 0; i -= 1) {
    const event = events[i];
    if ("Toast" in event && event.Toast.kind === "AudioFallback") {
      fallbackMessage = event.Toast.message;
      break;
    }
  }

  return {
    active_route: { ...snapshot.active_route },
    volume_pct: snapshot.volume_pct,
    muted: snapshot.muted,
    is_fallback: snapshot.is_fallback,
    show_fallback_toast: snapshot.is_fallback || fallbackMessage !== null,
    fallback_message: fallbackMessage,
  };
}

export function selectCatalogViewModel(
  items: readonly MediaItem[],
  filter?: CatalogFilter,
): CatalogViewModel {
  const normalizedQuery = filter?.query?.toLowerCase();
  const filtered: MediaItem[] = [];
  const groups: Record<string, MediaItem[]> = {};

  for (const item of items) {
    if (filter?.kind !== undefined && item.kind !== filter.kind) {
      continue;
    }
    const groupKey = item.category ?? UNCATEGORIZED;
    if (filter?.category !== undefined && groupKey !== filter.category) {
      continue;
    }
    if (
      normalizedQuery !== undefined &&
      normalizedQuery.length > 0 &&
      !item.title.toLowerCase().includes(normalizedQuery)
    ) {
      continue;
    }
    filtered.push(item);
    if (!Object.prototype.hasOwnProperty.call(groups, groupKey)) {
      Object.defineProperty(groups, groupKey, {
        value: [],
        enumerable: true,
        writable: true,
        configurable: true,
      });
    }
    groups[groupKey].push(item);
  }

  return {
    items: filtered,
    groups,
    total: filtered.length,
  };
}
