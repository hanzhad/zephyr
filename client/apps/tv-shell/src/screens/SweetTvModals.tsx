import type { ReactElement } from 'react';
import { formatClockTime, formatDurationMs, t } from '@tvos/protocol';
import {
  EmptyState,
  FilterPills,
  GlassModal,
  GlassSkeletonRow,
  ImageBox,
  OptionRow,
  RADII,
  SPACING,
  Stack,
  StatusPill,
  Text,
  type FilterPillItem,
  type ModalAction,
  type ThemeMode,
} from '@tvos/ui-kit';
import type { TvShellStore } from '../hooks/useTvShellStore.js';
import {
  collapseComingSoonEpisodes,
  computeTabWindow,
  isMovieComingSoon,
  resolveNextUpForShell,
} from '../utils/channels.js';

export interface SweetTvModalsProps {
  store: TvShellStore;
  theme?: ThemeMode;
}

const GUIDE_VISIBLE_TABS = 7;
const GUIDE_VISIBLE_ROWS = 7;
const EPISODES_VISIBLE_ROWS = 5;

export function SweetTvModals({
  store,
  theme = 'light',
}: SweetTvModalsProps): ReactElement | null {
  const {
    activeModal,
    locale,
    focus,
    guideChannel,
    guideDayOffset,
    guideDayTabs,
    guideRows,
    epgLoading,
    detailItem,
    detailSeasonIndex,
    vodDetailLoading,
    system,
  } = store;

  if (
    activeModal !== 'guide' &&
    activeModal !== 'movie_detail' &&
    activeModal !== 'series_detail'
  ) {
    return null;
  }

  const favSet = new Set(system.favourites);

  // 1. Channel 7-Day EPG & Catch-Up Guide Modal
  if (activeModal === 'guide' && guideChannel) {
    const dayTabs = guideDayTabs;
    const activeDayIdx = Math.max(
      0,
      dayTabs.findIndex((tab) => tab.offset === guideDayOffset)
    );
    const tabAnchorIdx =
      focus.modalZone === 'tabs' ? focus.modalIndex : activeDayIdx;
    const tabWindow = computeTabWindow(
      dayTabs.length,
      tabAnchorIdx,
      GUIDE_VISIBLE_TABS
    );
    const visibleTabItems: FilterPillItem[] = dayTabs
      .slice(tabWindow.start, tabWindow.end)
      .map((tab) => ({
        id: tab.id,
        label: tab.label,
      }));
    const activeDayTabId =
      dayTabs[activeDayIdx]?.id ?? visibleTabItems[0]?.id ?? '';
    const focusedTabIndex =
      focus.modalZone === 'tabs' &&
      focus.modalIndex >= tabWindow.start &&
      focus.modalIndex < tabWindow.end
        ? focus.modalIndex - tabWindow.start
        : -1;

    const isFav = Boolean(
      guideChannel.favourite || favSet.has(`ch:${guideChannel.id}`)
    );

    const clampedListFocus =
      guideRows.length > 0
        ? Math.max(
            0,
            Math.min(
              focus.modalZone === 'list' ? focus.modalIndex : 0,
              guideRows.length - 1
            )
          )
        : 0;
    const visibleStart = Math.max(
      0,
      Math.min(
        clampedListFocus - 3,
        Math.max(0, guideRows.length - GUIDE_VISIBLE_ROWS)
      )
    );
    const visibleRows = guideRows.slice(
      visibleStart,
      visibleStart + GUIDE_VISIBLE_ROWS
    );

    const guideSubtitle =
      guideChannel.archiveHours > 0
        ? `${t(locale, 'sweettv.guide')} · ${t(locale, 'sweettv.archive')} ${guideChannel.archiveHours}h`
        : t(locale, 'sweettv.guide');

    const guideActions: ModalAction[] = [
      {
        id: 'fav',
        label: isFav
          ? t(locale, 'sweettv.inFavourites')
          : t(locale, 'sweettv.addFavourite'),
        icon: isFav ? 'starFilled' : 'star',
        variant: 'tonal',
        focused: focus.modalZone === 'actions' && focus.modalIndex === 0,
      },
    ];

    return (
      <GlassModal
        title={`${guideChannel.number}. ${guideChannel.title}`}
        subtitle={guideSubtitle}
        secondaryActions={guideActions}
        closeFocused={focus.modalZone === 'actions' && focus.modalIndex === 1}
        width={1180}
        height={820}
        theme={theme}
      >
        <Stack direction="column" gap={SPACING.md} flexGrow={1}>
          {visibleTabItems.length > 0 ? (
            <FilterPills
              items={visibleTabItems}
              activeId={activeDayTabId}
              focusedIndex={focusedTabIndex}
              compact
              theme={theme}
            />
          ) : null}

          {epgLoading ? (
            <Stack direction="column" gap={SPACING.sm} flexGrow={1}>
              <GlassSkeletonRow width="100%" theme={theme} />
              <GlassSkeletonRow width="100%" theme={theme} />
              <GlassSkeletonRow width="100%" theme={theme} />
              <GlassSkeletonRow width="100%" theme={theme} />
            </Stack>
          ) : visibleRows.length === 0 ? (
            <Stack
              direction="column"
              align="center"
              justify="center"
              flexGrow={1}
            >
              <EmptyState
                icon="guide"
                title={t(locale, 'sweettv.noProgramInfo')}
                theme={theme}
              />
            </Stack>
          ) : (
            <Stack direction="column" gap={SPACING.xs} flexGrow={1}>
              {visibleRows.map((row, offset) => {
                const realIdx = visibleStart + offset;
                const focused =
                  focus.modalZone === 'list' && focus.modalIndex === realIdx;
                const statusBadge =
                  row.status === 'live'
                    ? t(locale, 'common.live')
                    : row.status === 'archive'
                      ? t(locale, 'sweettv.archive')
                      : row.status === 'future'
                        ? t(locale, 'common.soon')
                        : t(locale, 'sweettv.noArchive');

                return (
                  <OptionRow
                    key={row.program.id}
                    label={row.program.title}
                    subtitle={formatClockTime(row.program.startMs)}
                    value={statusBadge}
                    icon={
                      row.status === 'live'
                        ? 'play'
                        : row.status === 'archive'
                          ? 'archive'
                          : 'clock'
                    }
                    selected={row.status === 'live'}
                    focused={focused}
                    theme={theme}
                  />
                );
              })}
            </Stack>
          )}
        </Stack>
      </GlassModal>
    );
  }

  // 2. Movie Detail Modal (<= 1 Primary CTA, zero metadata tautology)
  if (activeModal === 'movie_detail' && detailItem) {
    const comingSoon = isMovieComingSoon(detailItem);
    const resume = system.resumePositions[`vod:${detailItem.id}`];
    const hasResume = Boolean(resume && resume.positionMs > 0);
    const isFav = Boolean(
      detailItem.favourite || favSet.has(`vod:${detailItem.id}`)
    );

    const metaText = [
      detailItem.year ? String(detailItem.year) : '',
      detailItem.imdb ? `IMDb ${detailItem.imdb}` : '',
      detailItem.durationMs ? formatDurationMs(detailItem.durationMs) : '',
    ]
      .filter(Boolean)
      .join(' · ');

    const subtitle = metaText || t(locale, 'sweettv.sectionMovies');
    const description =
      detailItem.description && detailItem.description !== subtitle
        ? detailItem.description
        : detailItem.subtitle && detailItem.subtitle !== subtitle
          ? detailItem.subtitle
          : '';

    const primaryLabel = comingSoon
      ? t(locale, 'common.soon')
      : hasResume
        ? t(locale, 'sweettv.continueFrom', {
            time: formatDurationMs(resume!.positionMs),
          })
        : t(locale, 'common.watch');

    const secondaryActions: ModalAction[] = [
      ...(comingSoon
        ? [
            {
              id: 'soon',
              label: primaryLabel,
              icon: 'clock' as const,
              variant: 'secondary' as const,
              disabled: true,
              focused: focus.modalZone === 'actions' && focus.modalIndex === 0,
            },
          ]
        : []),
      {
        id: 'from_start',
        label: t(locale, 'player.fromStart'),
        icon: 'replay',
        variant: 'tonal',
        disabled: comingSoon,
        focused: focus.modalZone === 'actions' && focus.modalIndex === 1,
      },
      {
        id: 'fav',
        label: isFav
          ? t(locale, 'sweettv.inFavourites')
          : t(locale, 'sweettv.addFavourite'),
        icon: isFav ? 'starFilled' : 'star',
        variant: 'tonal',
        focused: focus.modalZone === 'actions' && focus.modalIndex === 2,
      },
    ];

    return (
      <GlassModal
        title={detailItem.title}
        subtitle={subtitle}
        primaryAction={
          !comingSoon
            ? {
                label: primaryLabel,
                icon: 'play',
                focused:
                  focus.modalZone === 'actions' && focus.modalIndex === 0,
              }
            : undefined
        }
        secondaryActions={secondaryActions}
        closeFocused={focus.modalZone === 'actions' && focus.modalIndex === 3}
        width={1140}
        theme={theme}
      >
        <Stack direction="row" gap={SPACING.xl} align="flex-start">
          <ImageBox
            src={detailItem.posterUri || undefined}
            width={280}
            height={420}
            radius={RADII.lg}
            resizeMode="cover"
            fallbackSeed={detailItem.title}
            theme={theme}
          />

          <Stack
            direction="column"
            gap={SPACING.md}
            flexGrow={1}
            flexShrink={1}
          >
            {description.length > 0 ? (
              <Text role="bodyLg" tone="secondary" theme={theme} maxLines={6}>
                {description}
              </Text>
            ) : null}
            {comingSoon ? (
              <Stack direction="row">
                <StatusPill
                  label={t(locale, 'sweettv.comingSoon')}
                  tone="warning"
                  icon="clock"
                  theme={theme}
                />
              </Stack>
            ) : null}
          </Stack>
        </Stack>
      </GlassModal>
    );
  }

  // 3. Series Detail Modal (<= 1 Primary CTA, zero metadata tautology)
  if (activeModal === 'series_detail' && detailItem) {
    const seasons = detailItem.seasons ?? [];
    const activeSeason = seasons[detailSeasonIndex] ?? seasons[0];
    const nextUp = resolveNextUpForShell(detailItem, system.resumePositions);
    const collapsed = activeSeason
      ? collapseComingSoonEpisodes(
          activeSeason.episodes,
          t(locale, 'common.soon')
        )
      : [];
    const prefix =
      detailItem.kind === 'show_tv' || detailItem.kind === 'show_vod'
        ? 'show:'
        : 'vod:';
    const isFav = Boolean(
      detailItem.favourite || favSet.has(`${prefix}${detailItem.id}`)
    );

    const nextUpLabel = !nextUp
      ? t(locale, 'common.soon')
      : nextUp.mode === 'resume'
        ? t(locale, 'sweettv.continueEpisode', {
            s: nextUp.seasonNumber,
            e: nextUp.episode.number,
            time: formatDurationMs(nextUp.resumePositionMs),
          })
        : t(locale, 'sweettv.nextUp', {
            s: nextUp.seasonNumber,
            e: nextUp.episode.number,
          });

    const clampedListFocus =
      collapsed.length > 0
        ? Math.max(
            0,
            Math.min(
              focus.modalZone === 'list' ? focus.modalIndex : 0,
              collapsed.length - 1
            )
          )
        : 0;
    const visibleStart = Math.max(
      0,
      Math.min(
        clampedListFocus - 2,
        Math.max(0, collapsed.length - EPISODES_VISIBLE_ROWS)
      )
    );
    const visibleEpisodes = collapsed.slice(
      visibleStart,
      visibleStart + EPISODES_VISIBLE_ROWS
    );

    const seriesMeta = [
      detailItem.year ? String(detailItem.year) : '',
      detailItem.imdb ? `IMDb ${detailItem.imdb}` : '',
      seasons.length > 0
        ? t(locale, 'sweettv.seasonsCount', { n: seasons.length })
        : '',
    ]
      .filter(Boolean)
      .join(' · ');

    const subtitle = seriesMeta || t(locale, 'sweettv.sectionSeries');
    const description =
      detailItem.description && detailItem.description !== subtitle
        ? detailItem.description
        : detailItem.subtitle && detailItem.subtitle !== subtitle
          ? detailItem.subtitle
          : '';

    const seasonPills: FilterPillItem[] = seasons.map((s) => ({
      id: String(s.number),
      label: t(locale, 'sweettv.seasonNumber', { n: s.number }),
    }));

    const secondaryActions: ModalAction[] = [
      ...(!nextUp
        ? [
            {
              id: 'soon',
              label: nextUpLabel,
              icon: 'clock' as const,
              variant: 'secondary' as const,
              disabled: true,
              focused: focus.modalZone === 'actions' && focus.modalIndex === 0,
            },
          ]
        : []),
      {
        id: 'from_start',
        label: t(locale, 'player.fromStart'),
        icon: 'replay',
        variant: 'tonal',
        disabled: !nextUp,
        focused: focus.modalZone === 'actions' && focus.modalIndex === 1,
      },
      {
        id: 'fav',
        label: isFav
          ? t(locale, 'sweettv.inFavourites')
          : t(locale, 'sweettv.addFavourite'),
        icon: isFav ? 'starFilled' : 'star',
        variant: 'tonal',
        focused: focus.modalZone === 'actions' && focus.modalIndex === 2,
      },
    ];

    return (
      <GlassModal
        title={detailItem.title}
        subtitle={subtitle}
        primaryAction={
          nextUp
            ? {
                label: nextUpLabel,
                icon: 'play',
                focused:
                  focus.modalZone === 'actions' && focus.modalIndex === 0,
              }
            : undefined
        }
        secondaryActions={secondaryActions}
        closeFocused={focus.modalZone === 'actions' && focus.modalIndex === 3}
        width={1180}
        height={820}
        theme={theme}
      >
        <Stack direction="column" gap={SPACING.md} flexGrow={1}>
          {description.length > 0 ? (
            <Text role="bodyMd" tone="secondary" theme={theme} maxLines={2}>
              {description}
            </Text>
          ) : null}

          {seasonPills.length > 0 ? (
            <FilterPills
              items={seasonPills}
              activeId={String(activeSeason?.number ?? '')}
              focusedIndex={focus.modalZone === 'tabs' ? focus.modalIndex : -1}
              compact
              theme={theme}
            />
          ) : null}

          {vodDetailLoading ? (
            <Stack direction="column" gap={SPACING.sm} flexGrow={1}>
              <GlassSkeletonRow width="100%" theme={theme} />
              <GlassSkeletonRow width="100%" theme={theme} />
              <GlassSkeletonRow width="100%" theme={theme} />
              <GlassSkeletonRow width="100%" theme={theme} />
            </Stack>
          ) : visibleEpisodes.length === 0 ? (
            <Stack
              direction="column"
              align="center"
              justify="center"
              flexGrow={1}
            >
              <EmptyState
                icon="series"
                title={t(locale, 'sweettv.comingSoon')}
                theme={theme}
              />
            </Stack>
          ) : (
            <Stack direction="column" gap={SPACING.xs} flexGrow={1}>
              {visibleEpisodes.map((row, offset) => {
                const realIdx = visibleStart + offset;
                const focused =
                  focus.modalZone === 'list' && focus.modalIndex === realIdx;
                return (
                  <OptionRow
                    key={row.id}
                    label={row.title}
                    value={
                      row.comingSoon
                        ? t(locale, 'common.soon')
                        : row.durationMs
                          ? formatDurationMs(row.durationMs)
                          : undefined
                    }
                    icon={row.comingSoon ? 'clock' : 'play'}
                    focused={focused}
                    theme={theme}
                  />
                );
              })}
            </Stack>
          )}
        </Stack>
      </GlassModal>
    );
  }

  return null;
}
