import type { ReactElement } from 'react';
import {
  findProgramsAtPosition,
  formatClockTime,
  formatDurationMs,
  t,
  type LocaleCode,
} from '@tvos/protocol';
import {
  Box,
  GlassButton,
  GlassCard,
  RADII,
  SPACING,
  Stack,
  StatusPill,
  Text,
  TvCatalogTemplate,
  TvLiveShellTemplate,
  type AppPillNavItem,
  type ArchiveProgramItem,
  type CatalogItem,
  type FilterPillItem,
  type LiveChannelItem,
  type ThemeMode,
} from '@tvos/ui-kit';
import {
  getSweetTvGridGeometry,
  type FocusState,
  type SweetTvSectionId,
} from '../focus-engine.js';
import type { TvShellStore } from '../hooks/useTvShellStore.js';
import {
  buildSplitEpgProgramRows,
  computeTabWindow,
  normalizeSweetTvChips,
  resolveHeroArtwork,
} from '../utils/channels.js';

export interface SweetTvScreenProps {
  store: TvShellStore;
  theme?: ThemeMode;
  /** Optional explicit in-card Catch-Up Archive flip override (also read from extended focus state when present) */
  archiveChannelId?: string | null;
  archiveFocusedIndex?: number;
  archiveBackFocused?: boolean;
}

const SECTION_LABEL_KEY: Record<SweetTvSectionId, Parameters<typeof t>[1]> = {
  search: 'sweettv.sectionSearch',
  continue: 'sweettv.sectionContinue',
  favourites: 'sweettv.sectionFavourites',
  shows: 'sweettv.sectionShows',
  series: 'sweettv.sectionSeries',
  movies: 'sweettv.sectionMovies',
  channels: 'sweettv.sectionChannels',
};

const SORT_LABEL_KEY: Record<string, Parameters<typeof t>[1]> = {
  popular: 'sweettv.sortPopular',
  imdb: 'sweettv.sortImdb',
  newest: 'sweettv.sortNewest',
  alpha: 'sweettv.sortAlpha',
};

const LIVE_VISIBLE_ROWS = 7;
const LIVE_MAX_VISIBLE_CHIPS = 4;

function getLiveNavLabel(locale: LocaleCode): string {
  if (locale === 'uk') return 'Ефір';
  if (locale === 'ru') return 'Эфир';
  return 'Live';
}

function getSavedNavLabel(locale: LocaleCode): string {
  if (locale === 'uk') return 'Збережені';
  if (locale === 'ru') return 'Сохранённые';
  return 'Saved';
}

function getResetFilterLabel(locale: LocaleCode): string {
  if (locale === 'uk') return 'Скинути фільтр';
  if (locale === 'en') return 'Reset filter';
  return 'Сбросить фильтр';
}

function mapSectionToNavId(section: SweetTvSectionId): string {
  if (section === 'channels') return 'channels';
  if (section === 'movies') return 'movies';
  if (section === 'series' || section === 'shows') return 'series';
  if (section === 'favourites' || section === 'continue') return 'favourites';
  return 'search';
}

interface ExtendedArchiveFocus {
  sweettvArchiveOpen?: boolean;
  sweettvArchiveChannelId?: string | null;
  sweettvArchiveIndex?: number;
  sweettvArchiveBackFocused?: boolean;
}

export function SweetTvScreen({
  store,
  theme = 'light',
  archiveChannelId,
  archiveFocusedIndex,
  archiveBackFocused,
}: SweetTvScreenProps): ReactElement {
  const {
    locale,
    focus,
    channels,
    epgByChannel,
    clockNowMs,
    sweettvItems,
    sweettvChips,
    sweettvFilter,
    sweettvPendingFilter,
    sweettvSort,
    sweettvQuery,
    sweettvLoading,
    sweettvSettling,
    sweettvLivePreviewChannelId,
    system,
  } = store;

  const activeModalOpen = store.activeModal !== null;
  const isFocused = (zone: FocusState['zone'], index: number): boolean =>
    !activeModalOpen && focus.zone === zone && focus.index === index;

  const isChannelsSection = focus.sweettvSection === 'channels';
  const showSkeleton =
    sweettvSettling || (sweettvLoading && sweettvItems.length === 0);
  const showEmpty =
    !sweettvLoading && !sweettvSettling && sweettvItems.length === 0;

  // Strictly SWEET.TV internal sections only (Live · Movies · Series · Saved + Search icon)
  const navItems: AppPillNavItem[] = [
    { id: 'channels', label: getLiveNavLabel(locale) },
    { id: 'movies', label: t(locale, 'sweettv.sectionMovies') },
    { id: 'series', label: t(locale, 'sweettv.sectionSeries') },
    { id: 'favourites', label: getSavedNavLabel(locale) },
  ];

  const activeNavId = mapSectionToNavId(focus.sweettvSection);
  const navZoneFocused = !activeModalOpen && focus.zone === 'sweettv_rail';
  const headerSearchFocused =
    !activeModalOpen && focus.zone === 'sweettv_header' && focus.index === 0;
  const searchFocused =
    headerSearchFocused || (navZoneFocused && activeNavId === 'search');
  const focusedNavIndex =
    navZoneFocused && activeNavId !== 'search'
      ? navItems.findIndex((item) => item.id === activeNavId)
      : -1;

  const normalizedChips = normalizeSweetTvChips(
    focus.sweettvSection,
    locale,
    sweettvChips
  );
  const activeChipId = sweettvPendingFilter ?? sweettvFilter;
  const rawFocusedChipIndex =
    !activeModalOpen && focus.zone === 'sweettv_chips' ? focus.index : -1;

  const clampedFocusedGridIndex =
    !activeModalOpen &&
    focus.zone === 'sweettv_grid' &&
    sweettvItems.length > 0
      ? Math.max(0, Math.min(focus.index, sweettvItems.length - 1))
      : -1;

  const favSet = new Set(system.favourites);

  const emptyTitle =
    focus.sweettvSection === 'continue'
      ? t(locale, 'sweettv.noContinue')
      : focus.sweettvSection === 'favourites'
        ? t(locale, 'sweettv.noFavourites')
        : t(locale, 'youtube.emptyTitle');

  const hasActiveFilterOrQuery =
    (activeChipId !== '' && activeChipId !== 'all' && activeChipId !== '0') ||
    sweettvQuery.trim().length > 0;

  const digitText =
    focus.digitJumpBuffer.length > 0
      ? t(locale, 'sweettv.channelNumber', { n: focus.digitJumpBuffer })
      : null;

  // View A: Live TV & 7-Day Catch-Up (Single 390px Frosted GlassDrillCard with in-card flip)
  if (isChannelsSection) {
    const activeChipIdx = Math.max(
      0,
      normalizedChips.findIndex((c) => c.id === activeChipId)
    );
    const chipAnchor =
      rawFocusedChipIndex >= 0 ? rawFocusedChipIndex : activeChipIdx;
    const chipWindow = computeTabWindow(
      normalizedChips.length,
      chipAnchor,
      LIVE_MAX_VISIBLE_CHIPS
    );
    const visibleChips: FilterPillItem[] = normalizedChips
      .slice(chipWindow.start, chipWindow.end)
      .map((chip) => ({
        id: chip.id,
        label: chip.label,
      }));
    const visibleFocusedChipIndex =
      rawFocusedChipIndex >= chipWindow.start &&
      rawFocusedChipIndex < chipWindow.end
        ? rawFocusedChipIndex - chipWindow.start
        : -1;

    const maxLiveScroll = Math.max(0, sweettvItems.length - LIVE_VISIBLE_ROWS);
    const safeScrollRow =
      sweettvItems.length === 0
        ? 0
        : Math.max(0, Math.min(focus.gridScrollRow, maxLiveScroll));
    const visibleSlice = sweettvItems.slice(
      safeScrollRow,
      safeScrollRow + LIVE_VISIBLE_ROWS
    );
    const visibleFocusedChannelIndex =
      clampedFocusedGridIndex >= safeScrollRow &&
      clampedFocusedGridIndex < safeScrollRow + LIVE_VISIBLE_ROWS
        ? clampedFocusedGridIndex - safeScrollRow
        : -1;

    const liveChannels: LiveChannelItem[] = visibleSlice.map((item) => {
      const ch = channels.find(
        (c) => c.id === item.id || c.id === item.channelId
      );
      const prog =
        ch && !item.channelId
          ? findProgramsAtPosition(
              epgByChannel[ch.id] ?? [],
              ch.id,
              clockNowMs
            ).currentProgram
          : null;
      const progFrac =
        prog && prog.endMs > prog.startMs
          ? Math.max(
              0,
              Math.min(
                1,
                (clockNowMs - prog.startMs) / (prog.endMs - prog.startMs)
              )
            )
          : 0;
      const timeRange = prog
        ? `${formatClockTime(prog.startMs)}–${formatClockTime(prog.endMs)}`
        : item.startMs
          ? formatClockTime(item.startMs)
          : undefined;

      return {
        id: item.id,
        title: item.title,
        channelNumber: ch && !item.channelId ? ch.number : undefined,
        logoUri:
          (ch && !item.channelId ? ch.logoUri : item.posterUri) || undefined,
        icon: 'tv',
        programTitle: prog?.title ?? item.subtitle,
        timeRange,
        progress: prog ? progFrac : undefined,
        hasArchive: Boolean(ch && ch.archiveHours > 0),
      };
    });

    // In-card Catch-Up Archive flip inside the same 390px GlassDrillCard
    const extFocus = focus as FocusState & ExtendedArchiveFocus;
    const isArchiveFlipped = Boolean(
      archiveChannelId || extFocus.sweettvArchiveOpen
    );
    const focusedItemCandidate =
      clampedFocusedGridIndex >= 0
        ? sweettvItems[clampedFocusedGridIndex]
        : sweettvItems[0];
    const targetArchiveChannelId =
      archiveChannelId ??
      extFocus.sweettvArchiveChannelId ??
      focusedItemCandidate?.channelId ??
      focusedItemCandidate?.id;
    const archiveChannel = isArchiveFlipped
      ? channels.find((c) => c.id === targetArchiveChannelId)
      : undefined;

    let archiveFlip:
      | {
          channelTitle: string;
          subtitle?: string;
          backLabel?: string;
          backFocused?: boolean;
          programs: readonly ArchiveProgramItem[];
          focusedProgramIndex?: number;
        }
      | null = null;

    if (isArchiveFlipped && archiveChannel) {
      const epgRows = buildSplitEpgProgramRows(
        epgByChannel[archiveChannel.id] ?? [],
        archiveChannel,
        locale,
        clockNowMs,
        formatClockTime,
        LIVE_VISIBLE_ROWS
      );
      const programs: ArchiveProgramItem[] = epgRows.map((row) => ({
        id: row.id,
        title: row.title,
        timeRange: `${row.timeLabel} · ${row.statusLabel}`,
        playable: row.status === 'live' || row.status === 'archive',
      }));
      const rawArchIdx =
        archiveFocusedIndex ?? extFocus.sweettvArchiveIndex ?? 0;
      const clampedArchIdx =
        programs.length > 0
          ? Math.max(0, Math.min(rawArchIdx, programs.length - 1))
          : -1;

      archiveFlip = {
        channelTitle: archiveChannel.title,
        subtitle:
          archiveChannel.archiveHours > 0
            ? `${t(locale, 'sweettv.archive')} · ${archiveChannel.archiveHours}h`
            : t(locale, 'sweettv.guide'),
        backLabel: t(locale, 'common.back'),
        backFocused:
          archiveBackFocused ?? Boolean(extFocus.sweettvArchiveBackFocused),
        programs,
        focusedProgramIndex: clampedArchIdx,
      };
    }

    return (
      <TvLiveShellTemplate
        appName={t(locale, 'sweettv.title')}
        appIcon="tv"
        brandMark="live-tv"
        navItems={navItems}
        activeNavId={activeNavId}
        focusedNavIndex={focusedNavIndex}
        searchFocused={searchFocused}
        filters={visibleChips}
        activeFilterId={activeChipId}
        pendingFilterId={sweettvPendingFilter}
        focusedFilterIndex={visibleFocusedChipIndex}
        channels={liveChannels}
        activeChannelId={sweettvLivePreviewChannelId ?? undefined}
        focusedChannelIndex={visibleFocusedChannelIndex}
        archiveFlip={archiveFlip}
        loading={sweettvLoading}
        settling={sweettvSettling}
        emptyTitle={emptyTitle}
        emptySubtitle={
          hasActiveFilterOrQuery ? getResetFilterLabel(locale) : undefined
        }
        digitOverlay={digitText}
        theme={theme}
      />
    );
  }

  // View B: Movies, Series, Saved, Search — Hero-Free 6-column 2:3 PosterTile Catalog
  const filterItems: FilterPillItem[] = normalizedChips.map((chip) => ({
    id: chip.id,
    label: chip.label,
  }));

  const { cols: CATALOG_COLUMNS, visibleRows: CATALOG_VISIBLE_ROWS } =
    getSweetTvGridGeometry(focus.sweettvSection, store.miniPlayerActive);
  const totalRows = Math.ceil(sweettvItems.length / CATALOG_COLUMNS);
  const maxCatalogScroll = Math.max(0, totalRows - CATALOG_VISIBLE_ROWS);
  const safeCatalogScrollRow =
    sweettvItems.length === 0
      ? 0
      : Math.max(0, Math.min(focus.gridScrollRow, maxCatalogScroll));
  const windowStart = safeCatalogScrollRow * CATALOG_COLUMNS;
  const windowEnd = windowStart + CATALOG_COLUMNS * CATALOG_VISIBLE_ROWS;

  const visibleCatalogItems: CatalogItem[] = sweettvItems
    .slice(windowStart, windowEnd)
    .map((item) => {
      const metaParts = [
        item.year ? String(item.year) : '',
        item.imdb ? `IMDb ${item.imdb}` : '',
        item.durationMs ? formatDurationMs(item.durationMs) : '',
      ].filter(Boolean);

      return {
        id: item.id,
        title: item.title,
        subtitle: metaParts.join(' · ') || item.subtitle,
        imageUri: item.posterUri || item.bannerUri || undefined,
        badge: item.imdb
          ? `IMDb ${item.imdb}`
          : item.year
            ? String(item.year)
            : undefined,
      };
    });

  const visibleFocusedCatalogIndex =
    clampedFocusedGridIndex >= windowStart &&
    clampedFocusedGridIndex < windowEnd
      ? clampedFocusedGridIndex - windowStart
      : -1;

  const focusedCandidate =
    clampedFocusedGridIndex >= 0
      ? sweettvItems[clampedFocusedGridIndex]
      : sweettvItems[0];

  const focusedMetaText = focusedCandidate
    ? [
        focusedCandidate.year ? String(focusedCandidate.year) : '',
        focusedCandidate.imdb ? `IMDb ${focusedCandidate.imdb}` : '',
        focusedCandidate.durationMs
          ? formatDurationMs(focusedCandidate.durationMs)
          : '',
      ]
        .filter(Boolean)
        .join(' · ') || focusedCandidate.subtitle
    : undefined;

  const focusedFavActive = focusedCandidate
    ? Boolean(
        focusedCandidate.favourite ||
          favSet.has(`vod:${focusedCandidate.id}`) ||
          favSet.has(`show:${focusedCandidate.id}`)
      )
    : false;

  const backdropUri = showSkeleton
    ? undefined
    : resolveHeroArtwork({
        horizontalPoster: focusedCandidate?.bannerUri,
        poster: focusedCandidate?.posterUri,
      }) || undefined;

  const emptyActionLabel = hasActiveFilterOrQuery
    ? getResetFilterLabel(locale)
    : focus.sweettvSection === 'continue' ||
        focus.sweettvSection === 'favourites'
      ? undefined
      : t(locale, 'common.retry');

  const sortLabel = t(
    locale,
    SORT_LABEL_KEY[sweettvSort] ?? 'sweettv.sortPopular'
  );

  // Compact focused-title metadata strip (<= 1 Primary CTA on viewport, zero giant HeroBanner)
  const metadataStrip =
    !showSkeleton && !showEmpty && focusedCandidate ? (
      <GlassCard
        intensity="base"
        theme={theme}
        radius={RADII.full}
        padding={SPACING.sm}
        paddingHorizontal={SPACING.lg}
      >
        <Stack
          direction="row"
          align="center"
          justify="space-between"
          gap={SPACING.lg}
        >
          <Stack
            direction="row"
            align="center"
            gap={SPACING.md}
            flexGrow={1}
            flexShrink={1}
          >
            <Text role="titleMd" tone="primary" theme={theme} maxLines={1}>
              {focusedCandidate.title}
            </Text>
            {focusedMetaText && focusedMetaText !== focusedCandidate.title ? (
              <Text role="bodyMd" tone="secondary" theme={theme} maxLines={1}>
                {focusedMetaText}
              </Text>
            ) : null}
            {sweettvQuery.trim().length > 0 ? (
              <StatusPill
                label={sweettvQuery}
                tone="accent"
                icon="search"
                theme={theme}
              />
            ) : null}
          </Stack>

          <Stack direction="row" align="center" gap={SPACING.sm}>
            <GlassButton
              label={sortLabel}
              variant="tonal"
              height={40}
              focused={isFocused('sweettv_header', 1)}
              theme={theme}
            />
            <GlassButton
              label={
                focusedFavActive
                  ? t(locale, 'sweettv.inFavourites')
                  : t(locale, 'sweettv.addFavourite')
              }
              icon={focusedFavActive ? 'starFilled' : 'star'}
              variant="tonal"
              height={40}
              focused={isFocused('sweettv_header', 2)}
              theme={theme}
            />
            <GlassButton
              label={t(locale, 'common.watch')}
              icon="play"
              variant="primary"
              height={40}
              theme={theme}
            />
          </Stack>
        </Stack>
      </GlassCard>
    ) : sweettvQuery.trim().length > 0 && !showSkeleton ? (
      <Box>
        <StatusPill
          label={`${t(locale, SECTION_LABEL_KEY[focus.sweettvSection])}: ${sweettvQuery}`}
          tone="accent"
          icon="search"
          theme={theme}
        />
      </Box>
    ) : undefined;

  return (
    <TvCatalogTemplate
      appName={t(locale, 'sweettv.title')}
      appIcon="tv"
      brandMark="live-tv"
      navItems={navItems}
      activeNavId={activeNavId}
      focusedNavIndex={focusedNavIndex}
      searchFocused={searchFocused}
      filters={filterItems}
      activeFilterId={activeChipId}
      pendingFilterId={sweettvPendingFilter}
      focusedFilterIndex={rawFocusedChipIndex}
      tileVariant="poster"
      columns={CATALOG_COLUMNS}
      items={visibleCatalogItems}
      focusedItemIndex={visibleFocusedCatalogIndex}
      loading={sweettvLoading}
      settling={sweettvSettling}
      emptyTitle={emptyTitle}
      emptySubtitle={
        hasActiveFilterOrQuery ? getResetFilterLabel(locale) : undefined
      }
      emptyActionLabel={emptyActionLabel}
      emptyActionFocused={isFocused('sweettv_empty', 0)}
      backdropUri={backdropUri}
      headerSlot={metadataStrip}
      theme={theme}
    />
  );
}
