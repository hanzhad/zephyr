import {
  t,
  type AbrCap,
  type CatalogMetaOption,
  type ChannelSummary,
  type EpgProgram,
  type LocaleCode,
  type SystemStateSnapshot,
  type TranslationKey,
  type VodCatalogItem,
} from '@tvos/protocol';

export const SWEETTV_CHANNEL_TABS: Record<LocaleCode, readonly CatalogMetaOption[]> = {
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

const UHD_4K_RX = /\b(?:4k|uhd)\b/i;

export function isUhdChannelTitle(title: string): boolean {
  return UHD_4K_RX.test(title);
}

/**
 * Filters 4K/UHD channels unless qualityCap === 'unlimited', and deduplicates
 * SD twins when an exact "<name> HD" channel exists.
 */
export function filterAndDeduplicateChannels(
  channels: readonly ChannelSummary[],
  qualityCap: AbrCap,
  categoryId = 'all',
  query = ''
): ChannelSummary[] {
  const afterCap =
    qualityCap === 'unlimited'
      ? [...channels]
      : channels.filter((ch) => !isUhdChannelTitle(ch.title));

  // Collect normalized base names that have an "<name> HD" counterpart
  const hdBases = new Set<string>();
  for (const ch of afterCap) {
    const trimmed = ch.title.trim();
    const match = /^(.*?)\s+HD$/i.exec(trimmed);
    if (match && match[1]) {
      hdBases.add(match[1].trim().toLowerCase());
    }
  }

  let deduped = afterCap.filter((ch) => {
    const trimmed = ch.title.trim();
    if (/\s+HD$/i.test(trimmed)) {
      return true;
    }
    return !hdBases.has(trimmed.toLowerCase());
  });

  if (categoryId && categoryId !== 'all') {
    deduped = deduped.filter((ch) => ch.categories?.includes(categoryId));
  }

  const q = query.trim().toLowerCase();
  if (q.length > 0) {
    deduped = deduped.filter(
      (ch) =>
        ch.title.toLowerCase().includes(q) || String(ch.number).includes(q)
    );
  }

  return deduped;
}

export function resolveHeroArtwork(sources: {
  programHero?: string | null;
  channelBanner?: string | null;
  horizontalPoster?: string | null;
  poster?: string | null;
}): string {
  return (
    sources.programHero ||
    sources.channelBanner ||
    sources.horizontalPoster ||
    sources.poster ||
    ''
  );
}

export type EpisodeItem = NonNullable<VodCatalogItem['seasons']>[number]['episodes'][number];

export interface CollapsedEpisodeRow {
  type: 'episode' | 'coming_soon_group';
  id: string;
  title: string;
  episode?: EpisodeItem;
  count?: number;
  durationMs?: number;
  comingSoon: boolean;
}

/**
 * Collapses consecutive unreleased future episodes into a single capped comingSoon row.
 */
export function collapseComingSoonEpisodes(
  episodes: readonly EpisodeItem[],
  comingSoonLabel: string
): CollapsedEpisodeRow[] {
  const rows: CollapsedEpisodeRow[] = [];
  let pendingSoon: EpisodeItem[] = [];

  const flushSoon = () => {
    if (pendingSoon.length === 0) return;
    const first = pendingSoon[0];
    rows.push({
      type: 'coming_soon_group',
      id: `soon_${first.id}`,
      title:
        pendingSoon.length === 1
          ? `${first.title} · ${comingSoonLabel}`
          : `${comingSoonLabel} (+${pendingSoon.length})`,
      episode: first,
      count: pendingSoon.length,
      comingSoon: true,
    });
    pendingSoon = [];
  };

  for (const ep of episodes) {
    if (ep.comingSoon) {
      pendingSoon.push(ep);
    } else {
      flushSoon();
      rows.push({
        type: 'episode',
        id: ep.id,
        title: `${ep.number}. ${ep.title}`,
        episode: ep,
        durationMs: ep.durationMs,
        comingSoon: false,
      });
    }
  }
  flushSoon();
  return rows;
}

export function isMovieComingSoon(item: VodCatalogItem & { released?: boolean }): boolean {
  if (item.released === false) return true;
  if (item.seasons && item.seasons.length > 0) {
    const hasPlayable = item.seasons.some((s) =>
      s.episodes.some((ep) => !ep.comingSoon)
    );
    return !hasPlayable;
  }
  return false;
}

export interface NextUpInfo {
  seasonIndex: number;
  seasonNumber: number;
  episode: EpisodeItem;
  resumePositionMs: number;
  mode: 'resume' | 'next' | 'start';
}

export function resolveNextUpForShell(
  item: VodCatalogItem,
  resumePositions: SystemStateSnapshot['resumePositions']
): NextUpInfo | null {
  if (!item.seasons || item.seasons.length === 0) return null;

  interface Entry {
    seasonIndex: number;
    episodeIndex: number;
    seasonNumber: number;
    episode: EpisodeItem;
    pos: number;
    watched: boolean;
    updatedAtMs: number;
  }

  const playable: Entry[] = [];
  item.seasons.forEach((season, si) => {
    season.episodes.forEach((ep, ei) => {
      if (ep.comingSoon) return;
      const rec = resumePositions[`vod:${item.id}:${ep.id}`];
      const pos = rec ? Math.max(0, rec.positionMs) : 0;
      const dur = rec?.durationMs || ep.durationMs;
      const watched = dur > 0 && pos >= Math.max(1, dur - 30_000);
      playable.push({
        seasonIndex: si,
        episodeIndex: ei,
        seasonNumber: season.number,
        episode: ep,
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
        b.seasonIndex - a.seasonIndex ||
        b.episodeIndex - a.episodeIndex
    );
    const chosen = unfinished[0];
    return {
      seasonIndex: chosen.seasonIndex,
      seasonNumber: chosen.seasonNumber,
      episode: chosen.episode,
      resumePositionMs: chosen.pos,
      mode: 'resume',
    };
  }

  const watched = playable.filter((e) => e.watched);
  if (watched.length > 0) {
    watched.sort(
      (a, b) =>
        b.updatedAtMs - a.updatedAtMs ||
        b.seasonIndex - a.seasonIndex ||
        b.episodeIndex - a.episodeIndex
    );
    const lastWatched = watched[0];
    const lastIdx = playable.indexOf(lastWatched);
    for (let i = lastIdx + 1; i < playable.length; i += 1) {
      if (!playable[i].watched) {
        return {
          seasonIndex: playable[i].seasonIndex,
          seasonNumber: playable[i].seasonNumber,
          episode: playable[i].episode,
          resumePositionMs: 0,
          mode: 'next',
        };
      }
    }
    return {
      seasonIndex: lastWatched.seasonIndex,
      seasonNumber: lastWatched.seasonNumber,
      episode: lastWatched.episode,
      resumePositionMs: 0,
      mode: 'start',
    };
  }

  const first = playable[0];
  return {
    seasonIndex: first.seasonIndex,
    seasonNumber: first.seasonNumber,
    episode: first.episode,
    resumePositionMs: 0,
    mode: 'start',
  };
}

export type GuideRowStatus = 'live' | 'archive' | 'expired' | 'future';

export interface GuideRow {
  program: EpgProgram;
  status: GuideRowStatus;
  playable: boolean;
}

export function classifyGuideProgram(
  program: EpgProgram,
  channel: ChannelSummary | undefined,
  nowMs: number
): GuideRow {
  if (program.startMs <= nowMs && nowMs < program.endMs) {
    return { program, status: 'live', playable: true };
  }
  if (program.startMs > nowMs) {
    return { program, status: 'future', playable: false };
  }
  const archiveHours = channel?.archiveHours ?? 0;
  const cutoffMs =
    archiveHours > 0 ? nowMs - archiveHours * 3_600_000 : Number.POSITIVE_INFINITY;
  const eligible =
    archiveHours > 0 &&
    program.canArchive !== false &&
    program.endMs > cutoffMs;
  return {
    program,
    status: eligible ? 'archive' : 'expired',
    playable: eligible,
  };
}

export type GuideDayTab = 'yesterday' | 'today' | 'tomorrow';

export interface GuideDayTabItem {
  offset: number;
  id: string;
  label: string;
  startMs: number;
  endMs: number;
}

export interface TabWindow {
  start: number;
  end: number;
  hasLeft: boolean;
  hasRight: boolean;
}

const DAY_MS = 86_400_000;

export function getDayBoundsMs(
  dayOffset: number,
  nowMs: number
): { startMs: number; endMs: number } {
  const d = new Date(nowMs);
  const startOfToday = new Date(
    d.getFullYear(),
    d.getMonth(),
    d.getDate(),
    0,
    0,
    0,
    0
  ).getTime();
  const startMs = startOfToday + dayOffset * DAY_MS;
  return { startMs, endMs: startMs + DAY_MS };
}

export function computeDayOffset(targetMs: number, nowMs: number): number {
  const { startMs: todayStart } = getDayBoundsMs(0, nowMs);
  const d = new Date(targetMs);
  const targetStart = new Date(
    d.getFullYear(),
    d.getMonth(),
    d.getDate(),
    0,
    0,
    0,
    0
  ).getTime();
  return Math.round((targetStart - todayStart) / DAY_MS);
}

export function buildGuideDayTabs(
  channel: ChannelSummary | undefined,
  locale: LocaleCode,
  nowMs: number
): GuideDayTabItem[] {
  const archiveDays = Math.max(
    0,
    Math.min(7, Math.floor((channel?.archiveHours ?? 0) / 24))
  );
  const futureDays = 3;
  const tabs: GuideDayTabItem[] = [];
  for (let offset = -archiveDays; offset <= futureDays; offset += 1) {
    const { startMs, endMs } = getDayBoundsMs(offset, nowMs);
    let id: string;
    let label: string;
    if (offset === -1) {
      id = 'yesterday';
      label = t(locale, 'common.yesterday');
    } else if (offset === 0) {
      id = 'today';
      label = t(locale, 'common.today');
    } else if (offset === 1) {
      id = 'tomorrow';
      label = t(locale, 'common.tomorrow');
    } else {
      id = `day:${offset}`;
      const dt = new Date(startMs);
      const dd = String(dt.getDate()).padStart(2, '0');
      const mm = String(dt.getMonth() + 1).padStart(2, '0');
      label = `${dd}.${mm}`;
    }
    tabs.push({ offset, id, label, startMs, endMs });
  }
  return tabs;
}

export function computeTabWindow(
  totalTabs: number,
  anchorIndex: number,
  maxVisible = 7
): TabWindow {
  if (totalTabs <= 0 || maxVisible <= 0) {
    return { start: 0, end: 0, hasLeft: false, hasRight: false };
  }
  if (totalTabs <= maxVisible) {
    return { start: 0, end: totalTabs, hasLeft: false, hasRight: false };
  }
  const clamped = Math.max(0, Math.min(anchorIndex, totalTabs - 1));
  const half = Math.floor(maxVisible / 2);
  let start = clamped - half;
  if (start < 0) start = 0;
  if (start + maxVisible > totalTabs) {
    start = totalTabs - maxVisible;
  }
  const end = start + maxVisible;
  return {
    start,
    end,
    hasLeft: start > 0,
    hasRight: end < totalTabs,
  };
}

export function mergeEpgPrograms(
  existing: readonly EpgProgram[],
  incoming: readonly EpgProgram[]
): EpgProgram[] {
  if (incoming.length === 0) return [...existing];
  const byId = new Map<string, EpgProgram>();
  for (const prog of existing) {
    byId.set(prog.id, prog);
  }
  for (const prog of incoming) {
    byId.set(prog.id, prog);
  }
  return Array.from(byId.values()).sort((a, b) => a.startMs - b.startMs);
}

export function filterProgramsByDay(
  programs: readonly EpgProgram[],
  day: GuideDayTab | number,
  nowMs: number
): EpgProgram[] {
  const offset =
    typeof day === 'number'
      ? day
      : day === 'yesterday'
        ? -1
        : day === 'tomorrow'
          ? 1
          : 0;
  const { startMs: rangeStart, endMs: rangeEnd } = getDayBoundsMs(offset, nowMs);

  return programs
    .filter((p) => p.endMs > rangeStart && p.startMs < rangeEnd)
    .sort((a, b) => a.startMs - b.startMs);
}

export function findDefaultGuideCursor(rows: readonly GuideRow[]): number {
  if (rows.length === 0) return 0;
  const liveIdx = rows.findIndex((r) => r.status === 'live');
  if (liveIdx >= 0) return liveIdx;
  const archiveIdx = rows.findIndex((r) => r.status === 'archive');
  if (archiveIdx >= 0) return archiveIdx;
  return 0;
}

/** @deprecated Legacy barrel export kept for apps/tv-shell/src/index.ts; unused by Wave 2 UI. */
export function getInitials(title: string): string {
  const words = title.trim().split(/\s+/).filter(Boolean);
  if (words.length === 0) return '?';
  if (words.length === 1) return words[0].slice(0, 2).toUpperCase();
  return (words[0][0] + words[1][0]).toUpperCase();
}

const SWEETTV_SECTION_TRANSLATIONS: Record<string, TranslationKey> = {
  search: 'sweettv.sectionSearch',
  continue: 'sweettv.sectionContinue',
  favourites: 'sweettv.sectionFavourites',
  shows: 'sweettv.sectionShows',
  series: 'sweettv.sectionSeries',
  movies: 'sweettv.sectionMovies',
  channels: 'sweettv.sectionChannels',
};

const YOUTUBE_SECTION_TRANSLATIONS: Record<string, TranslationKey> = {
  recommendations: 'youtube.sectionRecommendations',
  subscriptions: 'youtube.sectionSubscriptions',
  watch_later: 'youtube.sectionWatchLater',
  history: 'youtube.sectionHistory',
  playlists: 'youtube.sectionPlaylists',
  trending: 'youtube.sectionTrending',
  search: 'youtube.sectionSearch',
};

export function getLocalizedSectionLabel(
  locale: LocaleCode,
  appId: 'sweettv' | 'youtube',
  section: string
): string {
  const map =
    appId === 'sweettv'
      ? SWEETTV_SECTION_TRANSLATIONS
      : YOUTUBE_SECTION_TRANSLATIONS;
  const key = map[section];
  return key ? t(locale, key) : section;
}

const ALL_CHIP_LABEL_BY_SECTION: Partial<
  Record<string, Record<LocaleCode, string>>
> = {
  series: {
    ru: 'Все сериалы',
    uk: 'Усі серіали',
    en: 'All series',
  },
  shows: {
    ru: 'Все шоу',
    uk: 'Усі шоу',
    en: 'All shows',
  },
};

/**
 * Normalizes the "All" chip label for SWEET.TV Series ("Все сериалы") and Shows ("Все шоу").
 */
export function normalizeSweetTvChips(
  section: string,
  locale: LocaleCode,
  chips: readonly CatalogMetaOption[]
): readonly CatalogMetaOption[] {
  const override = ALL_CHIP_LABEL_BY_SECTION[section]?.[locale];
  if (!override) return chips;
  return chips.map((chip, idx) => {
    const isAllChip =
      chip.id === 'all' ||
      chip.id === '0' ||
      chip.id === '' ||
      (idx === 0 && /все фильмы|усі фільми|всі фільми|all movies/i.test(chip.label));
    return isAllChip ? { ...chip, label: override } : chip;
  });
}

export interface SplitEpgProgramRow {
  id: string;
  timeLabel: string;
  title: string;
  status: GuideRowStatus;
  statusLabel: string;
}

/**
 * Builds the vertical EPG/archive rows for the right pane of TvArchiveTemplate split mode,
 * anchored around the currently airing (or latest archive) program.
 */
export function buildSplitEpgProgramRows(
  programs: readonly EpgProgram[],
  channel: ChannelSummary | undefined,
  locale: LocaleCode,
  nowMs: number,
  formatTime: (ms: number) => string,
  maxRows = 6
): SplitEpgProgramRow[] {
  if (!channel || programs.length === 0) return [];
  const todayPrograms = filterProgramsByDay(programs, 0, nowMs);
  const source =
    todayPrograms.length > 0
      ? todayPrograms
      : [...programs].sort((a, b) => a.startMs - b.startMs);

  const classified = source.map((prog) => classifyGuideProgram(prog, channel, nowMs));
  const anchor = findDefaultGuideCursor(classified);
  const maxStart = Math.max(0, classified.length - maxRows);
  const start = Math.max(0, Math.min(anchor > 0 ? anchor - 1 : 0, maxStart));
  const slice = classified.slice(start, start + maxRows);

  return slice.map((row) => ({
    id: row.program.id,
    timeLabel: formatTime(row.program.startMs),
    title: row.program.title,
    status: row.status,
    statusLabel:
      row.status === 'live'
        ? t(locale, 'common.live')
        : row.status === 'archive'
          ? t(locale, 'sweettv.archive')
          : row.status === 'future'
            ? t(locale, 'common.soon')
            : t(locale, 'sweettv.noArchive'),
  }));
}
