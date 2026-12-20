import {
  formatDurationMs,
  resolveCacheUri,
  t,
  type AbrCap,
  type CatalogMetaOption,
  type ChannelSummary,
  type EpgProgram,
  type LocaleCode,
  type VodCatalogItem,
} from '@tvos/protocol';
import { parseTransportOptions } from '@tvos/mock-core';

export interface ScrubSample {
  timeMs: number;
  positionMs: number;
}

export const FINE_SCRUB_THRESHOLD_PX = 36;
export const SCRUB_RELEASE_LOOKBACK_MS = 80;
export const SEEK_COALESCE_WINDOW_MS = 600;

export function pickScrubReleasePosition(
  samples: readonly ScrubSample[],
  releaseTimeMs: number,
  fallbackPositionMs: number
): number {
  if (samples.length === 0) return fallbackPositionMs;
  const targetTime = releaseTimeMs - SCRUB_RELEASE_LOOKBACK_MS;
  let chosen = samples[0];
  for (const sample of samples) {
    if (sample.timeMs <= targetTime) {
      chosen = sample;
    } else {
      break;
    }
  }
  return chosen.positionMs;
}

export function formatSeekDeltaBadge(deltaMs: number, locale: LocaleCode): string {
  const absSec = Math.round(Math.abs(deltaMs) / 1000);
  const sign = deltaMs < 0 ? '−' : '+';
  const secUnit = locale === 'en' ? 's' : 'с';
  const minUnit = locale === 'en' ? 'm' : locale === 'uk' ? 'хв' : 'м';
  if (absSec >= 60 && absSec % 60 === 0) {
    return `${sign}${absSec / 60}${minUnit}`;
  }
  return `${sign}${absSec}${secUnit}`;
}

export function filterVisibleChannels(
  channels: readonly ChannelSummary[],
  qualityCap: AbrCap
): ChannelSummary[] {
  const hdRoots = new Set<string>();
  for (const ch of channels) {
    const trimmed = ch.title.trim();
    if (/\s+HD$/i.test(trimmed)) {
      hdRoots.add(trimmed.replace(/\s+HD$/i, '').toLowerCase());
    }
  }

  return channels.filter((ch) => {
    const trimmed = ch.title.trim();
    const is4k = /\b(4k|uhd)\b/i.test(trimmed);
    if (is4k && qualityCap !== 'unlimited') {
      return false;
    }
    if (!/\s+HD$/i.test(trimmed) && hdRoots.has(trimmed.toLowerCase())) {
      return false;
    }
    return true;
  });
}

export function isGoogleApiKeyValid(value: string): boolean {
  return /^AIza[0-9A-Za-z_-]{8,}$/.test(value.trim());
}

export function isGoogleClientIdValid(value: string): boolean {
  return /^[0-9]{6,}-[0-9a-zA-Z_-]+\.apps\.googleusercontent\.com$/.test(
    value.trim()
  );
}

export function isGoogleClientSecretValid(value: string): boolean {
  return /^GOCSPX-[0-9A-Za-z_-]{6,}$/.test(value.trim());
}

export function jpegBytesToUrl(
  jpeg: Uint8Array
): { url: string; revoke: boolean } {
  if (
    typeof URL !== 'undefined' &&
    typeof URL.createObjectURL === 'function' &&
    typeof Blob !== 'undefined'
  ) {
    try {
      const blob = new Blob([jpeg], { type: 'image/jpeg' });
      return { url: URL.createObjectURL(blob), revoke: true };
    } catch {
      // Fall back to base64 data URI
    }
  }
  let binary = '';
  const chunk = 0x8000;
  for (let i = 0; i < jpeg.length; i += chunk) {
    binary += String.fromCharCode(...jpeg.subarray(i, i + chunk));
  }
  const b64 =
    typeof btoa === 'function'
      ? btoa(binary)
      : Buffer.from(jpeg).toString('base64');
  return { url: `data:image/jpeg;base64,${b64}`, revoke: false };
}

export interface NextUpInfo {
  seasonNumber: number;
  episodeId: string;
  episodeNumber: number;
  episodeTitle: string;
  resumePositionMs: number;
  mode: 'resume' | 'next' | 'start';
}

export function resolveNextUpForPhone(
  item: VodCatalogItem,
  resumePositions: Record<
    string,
    { positionMs: number; durationMs: number; updatedAtMs: number }
  >
): NextUpInfo | null {
  if (!item.seasons || item.seasons.length === 0) return null;

  type Entry = {
    seasonIdx: number;
    episodeIdx: number;
    seasonNumber: number;
    ep: NonNullable<VodCatalogItem['seasons']>[number]['episodes'][number];
    pos: number;
    watched: boolean;
    updatedAtMs: number;
  };

  const playable: Entry[] = [];
  item.seasons.forEach((season, si) => {
    season.episodes.forEach((ep, ei) => {
      if (ep.comingSoon) return;
      const rec = resumePositions[`vod:${item.id}:${ep.id}`];
      const pos = rec ? Math.max(0, rec.positionMs) : 0;
      const dur = rec?.durationMs || ep.durationMs;
      const watched = dur > 0 && pos >= Math.max(1, dur - 30_000);
      playable.push({
        seasonIdx: si,
        episodeIdx: ei,
        seasonNumber: season.number,
        ep,
        pos: watched ? 0 : pos,
        watched,
        updatedAtMs: rec?.updatedAtMs ?? 0,
      });
    });
  });

  if (playable.length === 0) return null;

  const unfinished = playable.filter((e) => e.pos > 0 && !e.watched);
  if (unfinished.length > 0) {
    unfinished.sort(
      (a, b) =>
        b.updatedAtMs - a.updatedAtMs ||
        b.seasonIdx - a.seasonIdx ||
        b.episodeIdx - a.episodeIdx
    );
    const chosen = unfinished[0];
    return {
      seasonNumber: chosen.seasonNumber,
      episodeId: chosen.ep.id,
      episodeNumber: chosen.ep.number,
      episodeTitle: chosen.ep.title,
      resumePositionMs: chosen.pos,
      mode: 'resume',
    };
  }

  const watched = playable.filter((e) => e.watched);
  if (watched.length > 0) {
    watched.sort(
      (a, b) =>
        b.updatedAtMs - a.updatedAtMs ||
        b.seasonIdx - a.seasonIdx ||
        b.episodeIdx - a.episodeIdx
    );
    const lastIdx = playable.indexOf(watched[0]);
    for (let i = lastIdx + 1; i < playable.length; i += 1) {
      if (!playable[i].watched) {
        return {
          seasonNumber: playable[i].seasonNumber,
          episodeId: playable[i].ep.id,
          episodeNumber: playable[i].ep.number,
          episodeTitle: playable[i].ep.title,
          resumePositionMs: 0,
          mode: 'next',
        };
      }
    }
  }

  const first = playable[0];
  return {
    seasonNumber: first.seasonNumber,
    episodeId: first.ep.id,
    episodeNumber: first.ep.number,
    episodeTitle: first.ep.title,
    resumePositionMs: 0,
    mode: 'start',
  };
}

export function formatResumeLabel(posMs: number): string {
  return formatDurationMs(posMs);
}

const CHANNEL_TABS_BY_LOCALE: Record<LocaleCode, CatalogMetaOption[]> = {
  ru: [
    { id: 'main', label: 'Основные' },
    { id: 'g:cinema', label: 'Кино и сериалы' },
    { id: 'g:knowledge', label: 'Познавательные' },
    { id: 'g:kids', label: 'Детские' },
    { id: 'g:sport', label: 'Спорт' },
    { id: 'g:news', label: 'Новости' },
    { id: 'g:music', label: 'Музыка' },
    { id: 'fast', label: '24/7' },
    { id: 'all', label: 'Все' },
  ],
  uk: [
    { id: 'main', label: 'Основні' },
    { id: 'g:cinema', label: 'Кіно та серіали' },
    { id: 'g:knowledge', label: 'Пізнавальні' },
    { id: 'g:kids', label: 'Дитячі' },
    { id: 'g:sport', label: 'Спорт' },
    { id: 'g:news', label: 'Новини' },
    { id: 'g:music', label: 'Музика' },
    { id: 'fast', label: '24/7' },
    { id: 'all', label: 'Усі' },
  ],
  en: [
    { id: 'main', label: 'Main' },
    { id: 'g:cinema', label: 'Movies & Series' },
    { id: 'g:knowledge', label: 'Knowledge' },
    { id: 'g:kids', label: 'Kids' },
    { id: 'g:sport', label: 'Sport' },
    { id: 'g:news', label: 'News' },
    { id: 'g:music', label: 'Music' },
    { id: 'fast', label: '24/7' },
    { id: 'all', label: 'All' },
  ],
};

export function getLocalizedChannelTabs(locale: LocaleCode): CatalogMetaOption[] {
  return CHANNEL_TABS_BY_LOCALE[locale] ?? CHANNEL_TABS_BY_LOCALE.ru;
}

export function getLocalizedSectionLabel(
  locale: LocaleCode,
  source: 'sweettv' | 'youtube',
  section: string
): string {
  if (source === 'sweettv') {
    const map: Record<string, Parameters<typeof t>[1]> = {
      channels: 'sweettv.sectionChannels',
      movies: 'sweettv.sectionMovies',
      series: 'sweettv.sectionSeries',
      shows: 'sweettv.sectionShows',
      favourites: 'sweettv.sectionFavourites',
      continue: 'sweettv.sectionContinue',
      search: 'sweettv.sectionSearch',
    };
    const key = map[section];
    return key ? t(locale, key) : section;
  }
  const ytMap: Record<string, Parameters<typeof t>[1]> = {
    recommendations: 'youtube.sectionRecommendations',
    subscriptions: 'youtube.sectionSubscriptions',
    watch_later: 'youtube.sectionWatchLater',
    history: 'youtube.sectionHistory',
    playlists: 'youtube.sectionPlaylists',
    trending: 'youtube.sectionTrending',
    search: 'youtube.sectionSearch',
  };
  const key = ytMap[section];
  return key ? t(locale, key) : section;
}

export function isProgramArchiveExpired(
  prog: EpgProgram,
  channel: ChannelSummary | null,
  nowMs: number
): boolean {
  if (prog.canArchive === false) return true;
  if (!channel || channel.archiveHours <= 0) return true;
  return prog.endMs <= nowMs - channel.archiveHours * 3_600_000;
}

export interface CatalogCacheKeyParams {
  appId: 'sweettv' | 'youtube';
  section: string;
  folderId?: string;
  chipId?: string;
  sortId?: string;
  query?: string;
  locale: LocaleCode;
  qualityCap: AbrCap;
}

export function buildCatalogCacheKey(params: CatalogCacheKeyParams): string {
  return JSON.stringify([
    params.appId,
    params.section,
    params.folderId ?? '',
    params.chipId ?? '',
    params.sortId ?? '',
    (params.query ?? '').trim(),
    params.locale,
    params.qualityCap,
  ]);
}

export function getPhoneCatalogFreshnessMs(
  source: 'sweettv' | 'youtube',
  section: string
): { freshMs: number; swrMs: number } {
  if (source === 'sweettv') {
    if (section === 'favourites' || section === 'continue') {
      return { freshMs: 0, swrMs: 0 };
    }
    if (section === 'search') {
      return { freshMs: 2 * 60_000, swrMs: 5 * 60_000 };
    }
    if (section === 'channels') {
      return { freshMs: 15 * 60_000, swrMs: 2 * 60 * 60_000 };
    }
    return { freshMs: 10 * 60_000, swrMs: 60 * 60_000 };
  }
  if (section === 'search') {
    return { freshMs: 2 * 60_000, swrMs: 5 * 60_000 };
  }
  return { freshMs: 5 * 60_000, swrMs: 30 * 60_000 };
}

export class CatalogTabCache<
  T extends {
    source: 'sweettv' | 'youtube';
    section: string;
    items: VodCatalogItem[];
    fetchedAtMs?: number;
  },
> {
  private readonly maxEntries: number;
  private readonly entries = new Map<string, T>();

  constructor(maxEntries = 64) {
    this.maxEntries = Math.max(1, maxEntries);
  }

  get(key: string): T | null {
    const found = this.entries.get(key);
    if (!found) return null;
    this.entries.delete(key);
    this.entries.set(key, found);
    return found;
  }

  set(key: string, value: T): void {
    if (this.entries.has(key)) {
      this.entries.delete(key);
    } else if (this.entries.size >= this.maxEntries) {
      const oldest = this.entries.keys().next().value;
      if (oldest !== undefined) {
        this.entries.delete(oldest);
      }
    }
    this.entries.set(key, value);
  }

  has(key: string): boolean {
    return this.entries.has(key);
  }

  deleteBySection(appId: 'sweettv' | 'youtube', section: string): void {
    for (const [key, value] of this.entries.entries()) {
      if (value.source === appId && value.section === section) {
        this.entries.delete(key);
      }
    }
  }

  updateItem(appId: 'sweettv' | 'youtube', updated: VodCatalogItem): void {
    for (const [key, slice] of this.entries.entries()) {
      if (slice.source !== appId) continue;
      let changed = false;
      const nextItems = slice.items.map((item) => {
        if (item.id === updated.id) {
          changed = true;
          return updated;
        }
        return item;
      });
      if (changed) {
        this.entries.set(key, { ...slice, items: nextItems });
      }
    }
  }

  markAllStale(): void {
    for (const [key, slice] of this.entries.entries()) {
      this.entries.set(key, { ...slice, fetchedAtMs: 0 });
    }
  }

  clear(): void {
    this.entries.clear();
  }

  get size(): number {
    return this.entries.size;
  }
}

export function resolvePhoneImageUrl(
  uri: string | undefined | null,
  baseHttpUrl?: string
): string {
  if (!uri) return '';
  const cleanBase = baseHttpUrl?.trim().replace(/\/+$/, '') ?? '';
  if (
    cleanBase.length > 0 &&
    uri.startsWith('https://') &&
    !uri.startsWith(`${cleanBase}/`)
  ) {
    return `${cleanBase}/cache/img?url=${encodeURIComponent(uri)}`;
  }
  return resolveCacheUri(uri, baseHttpUrl);
}

export type ImagePrefetchLoader = (
  resolvedUrl: string,
  onDone: (ok: boolean) => void
) => unknown;

export const DEFAULT_PHONE_IMAGE_ERROR_COOLDOWN_MS = 15_000;

interface CachedImageEntry {
  url: string;
  status: 'pending' | 'loaded' | 'error';
  failedAtMs?: number;
  handle?: unknown;
}

export class PhoneImageCache {
  private readonly maxEntries: number;
  private readonly errorCooldownMs: number;
  private readonly now: () => number;
  private readonly customLoader?: ImagePrefetchLoader;
  private readonly resolvedMemo = new Map<string, string>();
  private readonly preloaded = new Map<string, CachedImageEntry>();
  private fetchCount = 0;

  constructor(options?: {
    maxEntries?: number;
    errorCooldownMs?: number;
    now?: () => number;
    loader?: ImagePrefetchLoader;
  }) {
    this.maxEntries = Math.max(1, options?.maxEntries ?? 256);
    this.errorCooldownMs = Math.max(
      0,
      options?.errorCooldownMs ?? DEFAULT_PHONE_IMAGE_ERROR_COOLDOWN_MS
    );
    this.now = options?.now ?? (() => Date.now());
    this.customLoader = options?.loader;
  }

  resolve(uri: string | undefined | null, baseHttpUrl?: string): string {
    if (!uri) return '';
    const memoKey = `${baseHttpUrl?.trim() ?? ''}::${uri}`;
    const existing = this.resolvedMemo.get(memoKey);
    if (existing !== undefined) {
      this.resolvedMemo.delete(memoKey);
      this.resolvedMemo.set(memoKey, existing);
      return existing;
    }

    const resolved = resolvePhoneImageUrl(uri, baseHttpUrl);
    if (this.resolvedMemo.size >= this.maxEntries) {
      const oldest = this.resolvedMemo.keys().next().value;
      if (oldest !== undefined) {
        this.resolvedMemo.delete(oldest);
      }
    }
    this.resolvedMemo.set(memoKey, resolved);
    return resolved;
  }

  prefetch(uri: string | undefined | null, baseHttpUrl?: string): string {
    const resolved = this.resolve(uri, baseHttpUrl);
    if (!resolved) return '';

    const cached = this.preloaded.get(resolved);
    if (cached) {
      if (cached.status === 'error') {
        const elapsed = this.now() - (cached.failedAtMs ?? 0);
        if (elapsed < this.errorCooldownMs) {
          return resolved;
        }
        this.preloaded.delete(resolved);
      } else {
        this.preloaded.delete(resolved);
        this.preloaded.set(resolved, cached);
        return resolved;
      }
    }

    if (this.preloaded.size >= this.maxEntries) {
      const oldest = this.preloaded.keys().next().value;
      if (oldest !== undefined) {
        this.preloaded.delete(oldest);
      }
    }

    const entry: CachedImageEntry = { url: resolved, status: 'pending' };
    this.preloaded.set(resolved, entry);

    if (this.customLoader) {
      this.fetchCount += 1;
      entry.handle = this.customLoader(resolved, (ok) => {
        entry.status = ok ? 'loaded' : 'error';
        if (!ok) {
          entry.failedAtMs = this.now();
        }
      });
      return resolved;
    }

    if (resolved.startsWith('data:') || resolved.startsWith('blob:')) {
      entry.status = 'loaded';
      return resolved;
    }

    if (typeof Image !== 'undefined') {
      this.fetchCount += 1;
      const img = new Image();
      img.onload = () => {
        entry.status = 'loaded';
      };
      img.onerror = () => {
        entry.status = 'error';
        entry.failedAtMs = this.now();
      };
      img.src = resolved;
      entry.handle = img;
    } else {
      entry.status = 'loaded';
    }

    return resolved;
  }

  prefetchBatch(
    uris: ReadonlyArray<string | undefined | null>,
    baseHttpUrl?: string
  ): void {
    for (const uri of uris) {
      if (uri) {
        this.prefetch(uri, baseHttpUrl);
      }
    }
  }

  has(resolvedUrl: string): boolean {
    return this.preloaded.has(resolvedUrl);
  }

  clear(): void {
    this.resolvedMemo.clear();
    this.preloaded.clear();
  }

  getStats(): { size: number; maxEntries: number; fetchCount: number } {
    return {
      size: this.preloaded.size,
      maxEntries: this.maxEntries,
      fetchCount: this.fetchCount,
    };
  }
}

export function needsVodDetailHydration(
  source: 'sweettv' | 'youtube',
  item: VodCatalogItem
): boolean {
  if (source === 'sweettv') {
    if (
      item.kind === 'movie' ||
      item.kind === 'series' ||
      item.kind === 'show_tv' ||
      item.kind === 'show_vod'
    ) {
      return item.seasons === undefined || !item.description;
    }
    return false;
  }
  return !item.description;
}

export interface PhoneRemoteLocationConfig {
  host?: string;
  demo: boolean;
  lang?: LocaleCode;
  latencyMs?: number;
  baseHttpUrl?: string;
  locationProtocol?: string;
}

export function resolvePhoneRemoteLocation(
  search: string,
  location: { host?: string; protocol?: string }
): PhoneRemoteLocationConfig {
  const options = parseTransportOptions(search, {
    defaultHost: location.host,
  });
  const scheme = location.protocol === 'https:' ? 'https:' : 'http:';
  const baseHttpUrl =
    !options.demo && options.host ? `${scheme}//${options.host}` : undefined;
  return {
    ...options,
    baseHttpUrl,
    locationProtocol: location.protocol,
  };
}
