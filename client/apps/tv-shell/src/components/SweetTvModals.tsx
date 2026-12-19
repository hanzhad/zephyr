import type { ReactElement } from 'react';
import { Image, Text, View } from '@tvos/reconciler';
import { formatClockTime, formatDurationMs, t } from '@tvos/protocol';
import {
  Button,
  EmptyState,
  FocusFrame,
  Icon,
  ModalFrame,
} from '@tvos/ui-kit';
import type { TvShellStore } from '../hooks/useTvShellStore.js';
import { COLORS, RADII, TYPOGRAPHY } from '../theme.js';
import {
  collapseComingSoonEpisodes,
  computeTabWindow,
  isMovieComingSoon,
  resolveNextUpForShell,
} from '../utils/channels.js';

export interface SweetTvModalsProps {
  store: TvShellStore;
}

export function SweetTvModals({ store }: SweetTvModalsProps): ReactElement | null {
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

  if (activeModal === 'guide' && guideChannel) {
    const dayTabs = guideDayTabs;
    const activeDayIdx = Math.max(
      0,
      dayTabs.findIndex((tab) => tab.offset === guideDayOffset)
    );
    const tabAnchorIdx =
      focus.modalZone === 'tabs' ? focus.modalIndex : activeDayIdx;
    const tabWindow = computeTabWindow(dayTabs.length, tabAnchorIdx, 7);
    const visibleTabs = dayTabs.slice(tabWindow.start, tabWindow.end);
    const isFav = Boolean(guideChannel.favourite || favSet.has(`ch:${guideChannel.id}`));
    const listFocusIndex = focus.modalZone === 'list' ? focus.modalIndex : 0;
    const visibleStart = Math.max(
      0,
      Math.min(listFocusIndex - 3, Math.max(0, guideRows.length - 7))
    );
    const visibleRows = guideRows.slice(visibleStart, visibleStart + 7);

    const guideSubtitle =
      guideChannel.archiveHours > 0
        ? `${t(locale, 'sweettv.guide')} · ${t(locale, 'sweettv.archive')} ${guideChannel.archiveHours}h`
        : t(locale, 'sweettv.guide');

    return (
      <ModalFrame
        title={`${guideChannel.number}. ${guideChannel.title}`}
        subtitle={guideSubtitle}
        width={1280}
        height={820}
        padding={36}
        gap={20}
        surfaceColor={COLORS.surface}
        headerActions={
          <View style={{ flexDirection: 'row', alignItems: 'center', gap: 12 }}>
            <Button
              label={
                isFav
                  ? t(locale, 'sweettv.inFavourites')
                  : t(locale, 'sweettv.addFavourite')
              }
              icon={isFav ? 'starFilled' : 'star'}
              variant={isFav ? 'primary' : 'secondary'}
              accentColor={isFav ? COLORS.accentGold : COLORS.accentIce}
              size="sm"
              focused={focus.modalZone === 'actions' && focus.modalIndex === 0}
            />
            <Button
              label={t(locale, 'common.close')}
              icon="close"
              variant="secondary"
              size="sm"
              focused={focus.modalZone === 'actions' && focus.modalIndex === 1}
            />
          </View>
        }
      >
        {/* Day Tabs (horizontally windowed inside 1280px modal with vector chevrons) */}
        <View style={{ flexDirection: 'row', gap: 10, alignItems: 'center' }}>
          {tabWindow.hasLeft ? (
            <Icon name="chevronLeft" size={20} color={COLORS.textMuted} />
          ) : null}
          {visibleTabs.map((tab, offset) => {
            const idx = tabWindow.start + offset;
            const focused = focus.modalZone === 'tabs' && focus.modalIndex === idx;
            const active = guideDayOffset === tab.offset;
            return (
              <FocusFrame
                key={tab.id}
                focused={focused}
                borderRadius={RADII.pill}
                padding={3}
              >
                <View
                  style={{
                    height: 44,
                    paddingHorizontal: 18,
                    borderRadius: RADII.pill,
                    backgroundColor: active ? COLORS.accentIce : COLORS.surfaceHover,
                    justifyContent: 'center',
                  }}
                >
                  <Text
                    maxLines={1}
                    style={{
                      ...TYPOGRAPHY.chip,
                      fontSize: 20,
                      color: active ? COLORS.textDark : COLORS.textPrimary,
                    }}
                  >
                    {tab.label}
                  </Text>
                </View>
              </FocusFrame>
            );
          })}
          {tabWindow.hasRight ? (
            <Icon name="chevronRight" size={20} color={COLORS.textMuted} />
          ) : null}
        </View>

        {/* Borderless Program Schedule */}
        {visibleRows.length === 0 ? (
          <EmptyState
            icon="guide"
            title={epgLoading ? t(locale, 'common.loading') : t(locale, 'sweettv.noProgramInfo')}
            accentColor={COLORS.accentIce}
          />
        ) : (
          <View style={{ flexGrow: 1, gap: 8 }}>
            {visibleRows.map((row, offset) => {
              const realIdx = visibleStart + offset;
              const focused = focus.modalZone === 'list' && focus.modalIndex === realIdx;
              const dimmed = row.status === 'expired' || row.status === 'future';
              const statusBadge =
                row.status === 'live'
                  ? t(locale, 'common.live')
                  : row.status === 'archive'
                    ? t(locale, 'sweettv.archive')
                    : row.status === 'future'
                      ? t(locale, 'common.soon')
                      : t(locale, 'sweettv.noArchive');

              return (
                <FocusFrame
                  key={row.program.id}
                  focused={focused}
                  borderRadius={RADII.lg}
                  padding={3}
                >
                  <View
                    style={{
                      height: 66,
                      paddingHorizontal: 20,
                      borderRadius: RADII.lg,
                      backgroundColor: focused
                        ? COLORS.surfaceHover
                        : row.status === 'live'
                          ? COLORS.accentIceSoft
                          : COLORS.canvasAlt,
                      opacity: dimmed ? 0.52 : 1,
                      flexDirection: 'row',
                      justifyContent: 'space-between',
                      alignItems: 'center',
                      gap: 16,
                    }}
                  >
                    <View style={{ flexDirection: 'row', alignItems: 'center', gap: 18, flexGrow: 1 }}>
                      <Text
                        maxLines={1}
                        style={{
                          ...TYPOGRAPHY.cardTitle,
                          color: row.status === 'live' ? COLORS.accentIce : COLORS.textMuted,
                          width: 100,
                        }}
                      >
                        {formatClockTime(row.program.startMs)}
                      </Text>
                      <Text maxLines={1} style={{ ...TYPOGRAPHY.cardTitle, flexGrow: 1 }}>
                        {row.program.title}
                      </Text>
                    </View>
                    <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8 }}>
                      {row.status === 'live' ? (
                        <View
                          style={{
                            width: 8,
                            height: 8,
                            borderRadius: 4,
                            backgroundColor: COLORS.accentSignal,
                          }}
                        />
                      ) : row.status === 'archive' ? (
                        <Icon name="archive" size={16} color={COLORS.accentIce} />
                      ) : null}
                      <Text
                        maxLines={1}
                        style={{
                          ...TYPOGRAPHY.meta,
                          color:
                            row.status === 'live'
                              ? COLORS.textPrimary
                              : row.status === 'archive'
                                ? COLORS.accentIce
                                : COLORS.textMuted,
                          fontWeight: 700,
                        }}
                      >
                        {statusBadge}
                      </Text>
                    </View>
                  </View>
                </FocusFrame>
              );
            })}
          </View>
        )}
      </ModalFrame>
    );
  }

  if (activeModal === 'movie_detail' && detailItem) {
    const comingSoon = isMovieComingSoon(detailItem);
    const resume = system.resumePositions[`vod:${detailItem.id}`];
    const hasResume = Boolean(resume && resume.positionMs > 0);
    const isFav = Boolean(detailItem.favourite || favSet.has(`vod:${detailItem.id}`));

    const metaText = [
      detailItem.year ? String(detailItem.year) : '',
      detailItem.imdb ? `IMDb ${detailItem.imdb}` : '',
      detailItem.durationMs ? formatDurationMs(detailItem.durationMs) : '',
    ]
      .filter(Boolean)
      .join(' · ');

    const primaryLabel = comingSoon
      ? t(locale, 'common.soon')
      : hasResume
        ? t(locale, 'sweettv.continueFrom', {
            time: formatDurationMs(resume!.positionMs),
          })
        : t(locale, 'common.watch');

    return (
      <ModalFrame
        title={detailItem.title}
        subtitle={metaText || undefined}
        width={1220}
        padding={36}
        gap={24}
        surfaceColor={COLORS.surface}
      >
        <View style={{ flexDirection: 'row', gap: 36 }}>
          <View
            style={{
              width: 320,
              height: 480,
              borderRadius: RADII.xl,
              backgroundColor: COLORS.canvasAlt,
              overflow: 'hidden',
              justifyContent: 'center',
              alignItems: 'center',
            }}
          >
            {detailItem.posterUri ? (
              <Image
                src={detailItem.posterUri}
                resizeMode="cover"
                style={{ width: 320, height: 480 }}
              />
            ) : (
              <Icon name="movies" size={56} color={COLORS.textDim} />
            )}
          </View>

          <View style={{ flexGrow: 1, justifyContent: 'space-between', gap: 20 }}>
            <View style={{ gap: 14 }}>
              {metaText ? (
                <Text
                  maxLines={1}
                  style={{ ...TYPOGRAPHY.cardTitle, color: COLORS.accentGold }}
                >
                  {metaText}
                </Text>
              ) : null}
              <Text maxLines={4} style={{ ...TYPOGRAPHY.body, color: COLORS.textMuted }}>
                {detailItem.description ?? detailItem.subtitle ?? ''}
              </Text>
              {comingSoon ? (
                <Text maxLines={1} style={{ ...TYPOGRAPHY.cardTitle, color: COLORS.amber }}>
                  {t(locale, 'sweettv.comingSoon')}
                </Text>
              ) : null}
            </View>

            <View style={{ flexDirection: 'row', alignItems: 'center', gap: 12 }}>
              <Button
                label={primaryLabel}
                icon="play"
                variant={comingSoon ? 'secondary' : 'primary'}
                accentColor={COLORS.white}
                disabled={comingSoon}
                focused={focus.modalZone === 'actions' && focus.modalIndex === 0}
              />
              <Button
                label={t(locale, 'player.fromStart')}
                icon="replay"
                variant="secondary"
                disabled={comingSoon}
                focused={focus.modalZone === 'actions' && focus.modalIndex === 1}
              />
              <Button
                label={
                  isFav
                    ? t(locale, 'sweettv.inFavourites')
                    : t(locale, 'sweettv.addFavourite')
                }
                icon={isFav ? 'starFilled' : 'star'}
                variant={isFav ? 'primary' : 'secondary'}
                accentColor={COLORS.accentGold}
                focused={focus.modalZone === 'actions' && focus.modalIndex === 2}
              />
              <Button
                label={t(locale, 'common.close')}
                icon="close"
                variant="ghost"
                focused={focus.modalZone === 'actions' && focus.modalIndex === 3}
              />
            </View>
          </View>
        </View>
      </ModalFrame>
    );
  }

  if (activeModal === 'series_detail' && detailItem) {
    const seasons = detailItem.seasons ?? [];
    const activeSeason = seasons[detailSeasonIndex] ?? seasons[0];
    const nextUp = resolveNextUpForShell(detailItem, system.resumePositions);
    const collapsed = activeSeason
      ? collapseComingSoonEpisodes(activeSeason.episodes, t(locale, 'common.soon'))
      : [];
    const prefix =
      detailItem.kind === 'show_tv' || detailItem.kind === 'show_vod' ? 'show:' : 'vod:';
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

    const listFocusIndex = focus.modalZone === 'list' ? focus.modalIndex : 0;
    const visibleStart = Math.max(
      0,
      Math.min(listFocusIndex - 2, Math.max(0, collapsed.length - 5))
    );
    const visibleEpisodes = collapsed.slice(visibleStart, visibleStart + 5);

    const seriesMeta = [
      detailItem.year ? String(detailItem.year) : '',
      detailItem.imdb ? `IMDb ${detailItem.imdb}` : '',
      seasons.length > 0
        ? t(locale, 'sweettv.seasonsCount', { n: seasons.length })
        : '',
    ]
      .filter(Boolean)
      .join(' · ');

    return (
      <ModalFrame
        title={detailItem.title}
        subtitle={seriesMeta || undefined}
        width={1280}
        height={820}
        padding={36}
        gap={18}
        surfaceColor={COLORS.surface}
      >
        {detailItem.description || detailItem.subtitle ? (
          <Text maxLines={2} style={{ ...TYPOGRAPHY.body, color: COLORS.textMuted }}>
            {detailItem.description ?? detailItem.subtitle ?? ''}
          </Text>
        ) : null}

        {/* Season Tabs (borderless pill strip) */}
        {seasons.length > 0 ? (
          <View style={{ flexDirection: 'row', gap: 10 }}>
            {seasons.map((s, idx) => {
              const focused = focus.modalZone === 'tabs' && focus.modalIndex === idx;
              const active = idx === detailSeasonIndex;
              return (
                <FocusFrame
                  key={s.number}
                  focused={focused}
                  borderRadius={RADII.pill}
                  padding={3}
                >
                  <View
                    style={{
                      height: 44,
                      paddingHorizontal: 20,
                      borderRadius: RADII.pill,
                      backgroundColor: active ? COLORS.white : COLORS.surfaceHover,
                      justifyContent: 'center',
                    }}
                  >
                    <Text
                      maxLines={1}
                      style={{
                        ...TYPOGRAPHY.chip,
                        fontSize: 20,
                        color: active ? COLORS.textDark : COLORS.textPrimary,
                      }}
                    >
                      {t(locale, 'sweettv.seasonNumber', { n: s.number })}
                    </Text>
                  </View>
                </FocusFrame>
              );
            })}
          </View>
        ) : null}

        {/* Direct Wave 1 Action Buttons */}
        <View style={{ flexDirection: 'row', alignItems: 'center', gap: 12 }}>
          <Button
            label={nextUpLabel}
            icon="play"
            variant={nextUp ? 'primary' : 'secondary'}
            accentColor={COLORS.white}
            disabled={!nextUp}
            focused={focus.modalZone === 'actions' && focus.modalIndex === 0}
          />
          <Button
            label={t(locale, 'player.fromStart')}
            icon="replay"
            variant="secondary"
            disabled={!nextUp}
            focused={focus.modalZone === 'actions' && focus.modalIndex === 1}
          />
          <Button
            label={
              isFav
                ? t(locale, 'sweettv.inFavourites')
                : t(locale, 'sweettv.addFavourite')
            }
            icon={isFav ? 'starFilled' : 'star'}
            variant={isFav ? 'primary' : 'secondary'}
            accentColor={COLORS.accentGold}
            focused={focus.modalZone === 'actions' && focus.modalIndex === 2}
          />
        </View>

        {/* Borderless Episodes List */}
        <View style={{ flexGrow: 1, gap: 8 }}>
          {visibleEpisodes.length === 0 ? (
            <EmptyState
              icon="series"
              title={vodDetailLoading ? t(locale, 'common.loading') : t(locale, 'sweettv.comingSoon')}
              accentColor={COLORS.white}
            />
          ) : (
            visibleEpisodes.map((row, offset) => {
              const realIdx = visibleStart + offset;
              const focused = focus.modalZone === 'list' && focus.modalIndex === realIdx;
              return (
                <FocusFrame
                  key={row.id}
                  focused={focused}
                  borderRadius={RADII.lg}
                  padding={3}
                >
                  <View
                    style={{
                      height: 64,
                      paddingHorizontal: 20,
                      borderRadius: RADII.lg,
                      backgroundColor: focused ? COLORS.surfaceHover : COLORS.canvasAlt,
                      opacity: row.comingSoon ? 0.52 : 1,
                      flexDirection: 'row',
                      justifyContent: 'space-between',
                      alignItems: 'center',
                      gap: 14,
                    }}
                  >
                    <View style={{ flexDirection: 'row', alignItems: 'center', gap: 12, flexGrow: 1 }}>
                      {!row.comingSoon ? (
                        <Icon
                          name="play"
                          size={18}
                          color={focused ? COLORS.white : COLORS.textMuted}
                        />
                      ) : null}
                      <Text maxLines={1} style={{ ...TYPOGRAPHY.cardTitle, flexGrow: 1 }}>
                        {row.title}
                      </Text>
                    </View>
                    <Text
                      maxLines={1}
                      style={{
                        ...TYPOGRAPHY.meta,
                        color: row.comingSoon ? COLORS.amber : COLORS.textMuted,
                      }}
                    >
                      {row.comingSoon
                        ? t(locale, 'common.soon')
                        : row.durationMs
                          ? formatDurationMs(row.durationMs)
                          : ''}
                    </Text>
                  </View>
                </FocusFrame>
              );
            })
          )}
        </View>
      </ModalFrame>
    );
  }

  return null;
}
