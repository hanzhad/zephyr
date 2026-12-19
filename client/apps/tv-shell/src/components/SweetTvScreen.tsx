import type { ReactElement } from 'react';
import { Text, View } from '@tvos/reconciler';
import {
  findProgramsAtPosition,
  formatClockTime,
  formatDurationMs,
  t,
  type LocaleCode,
} from '@tvos/protocol';
import {
  SkeletonHero,
  TvArchiveTemplate,
  VOD_CINEMA_HERO_HEIGHT,
  VOD_CINEMA_STAGE_COLLAPSED_WIDTH,
  VodCinemaTemplate,
  type HeroBannerAction,
  type IconName,
  type NavigationRailItem,
  type TemplateHeaderAction,
  type TvArchiveItem,
  type TvArchiveProgramRow,
  type VodCinemaItem,
} from '@tvos/ui-kit';
import {
  SWEETTV_SECTIONS,
  type FocusState,
  type SweetTvSectionId,
} from '../focus-engine.js';
import type { TvShellStore } from '../hooks/useTvShellStore.js';
import {
  COLORS,
  RADII,
  SAFE_MARGIN_H,
  SAFE_MARGIN_V,
  TYPOGRAPHY,
} from '../theme.js';
import {
  buildSplitEpgProgramRows,
  normalizeSweetTvChips,
  resolveHeroArtwork,
} from '../utils/channels.js';

export interface SweetTvScreenProps {
  store: TvShellStore;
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

const SECTION_ICON_NAME: Record<SweetTvSectionId, IconName> = {
  search: 'search',
  continue: 'resume',
  favourites: 'star',
  shows: 'shows',
  series: 'series',
  movies: 'movies',
  channels: 'tv',
};

const SORT_LABEL_KEY: Record<string, Parameters<typeof t>[1]> = {
  popular: 'sweettv.sortPopular',
  imdb: 'sweettv.sortImdb',
  newest: 'sweettv.sortNewest',
  alpha: 'sweettv.sortAlpha',
};

function getResetFilterLabel(locale: LocaleCode): string {
  if (locale === 'uk') return 'Скинути фільтр';
  if (locale === 'en') return 'Reset filter';
  return 'Сбросить фильтр';
}

export function SweetTvScreen({ store }: SweetTvScreenProps): ReactElement {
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
    miniPlayerActive,
    system,
  } = store;

  const activeModalOpen = store.activeModal !== null;
  const isFocused = (zone: FocusState['zone'], index: number): boolean =>
    !activeModalOpen && focus.zone === zone && focus.index === index;

  const sectionTitle = t(locale, SECTION_LABEL_KEY[focus.sweettvSection]);
  const isChannelsSection = focus.sweettvSection === 'channels';
  const showSkeleton = sweettvSettling || (sweettvLoading && sweettvItems.length === 0);

  const favSet = new Set(system.favourites);
  const heroCandidate =
    focus.zone === 'sweettv_grid'
      ? sweettvItems[focus.index] ?? sweettvItems[0]
      : sweettvItems[0];

  const heroChannel = heroCandidate
    ? channels.find(
        (c) => c.id === heroCandidate.id || c.id === heroCandidate.channelId
      )
    : undefined;
  const heroProg =
    heroChannel && !heroCandidate?.channelId
      ? findProgramsAtPosition(
          epgByChannel[heroChannel.id] ?? [],
          heroChannel.id,
          clockNowMs
        ).currentProgram
      : null;

  const heroTitle = heroProg?.title ?? heroCandidate?.title ?? sectionTitle;
  const heroSubtitle = heroProg
    ? `${heroChannel?.title ?? ''} · ${formatClockTime(heroProg.startMs)}–${formatClockTime(heroProg.endMs)}`
    : heroCandidate?.channelId && heroCandidate.startMs
      ? `${heroChannel?.title ?? heroCandidate.subtitle ?? ''} · ${formatClockTime(heroCandidate.startMs)}`
      : heroCandidate?.subtitle;

  const heroImage = showSkeleton
    ? ''
    : resolveHeroArtwork({
        programHero: heroProg?.posterUri,
        channelBanner: heroChannel?.logoUri,
        horizontalPoster: heroCandidate?.bannerUri,
        poster: heroCandidate?.posterUri,
      });

  const isLivePreviewOn =
    Boolean(sweettvLivePreviewChannelId) &&
    !miniPlayerActive &&
    heroCandidate?.id === sweettvLivePreviewChannelId;

  const heroFavActive = heroCandidate
    ? Boolean(
        heroCandidate.favourite ||
          favSet.has(`ch:${heroCandidate.id}`) ||
          favSet.has(`vod:${heroCandidate.id}`) ||
          favSet.has(`show:${heroCandidate.id}`)
      )
    : false;

  const railItems: NavigationRailItem[] = SWEETTV_SECTIONS.map((sec) => ({
    id: sec,
    label: t(locale, SECTION_LABEL_KEY[sec]),
    iconName: SECTION_ICON_NAME[sec],
  }));

  const headerActions: TemplateHeaderAction[] = [
    {
      id: 'search',
      icon: 'search',
      label: sweettvQuery
        ? `${t(locale, 'common.search')}: ${sweettvQuery}`
        : t(locale, 'common.search'),
    },
    {
      id: 'sort',
      label: t(locale, SORT_LABEL_KEY[sweettvSort] ?? 'sweettv.sortPopular'),
    },
    {
      id: 'fav',
      icon: heroFavActive ? 'starFilled' : 'star',
      label: heroFavActive
        ? t(locale, 'sweettv.inFavourites')
        : t(locale, 'sweettv.addFavourite'),
      active: heroFavActive,
      accentColor: COLORS.accentGold,
      activeTextColor: COLORS.textDark,
    },
  ];

  const guideAction: TemplateHeaderAction | undefined =
    isChannelsSection && sweettvItems.length > 0
      ? {
          id: 'guide',
          icon: 'guide',
          label: t(locale, 'sweettv.guide'),
          accentColor: COLORS.accentIce,
          activeTextColor: COLORS.textDark,
        }
      : undefined;

  const normalizedChips = normalizeSweetTvChips(
    focus.sweettvSection,
    locale,
    sweettvChips
  );
  const activeChipId = sweettvPendingFilter ?? sweettvFilter;
  const focusedRailIndex =
    !activeModalOpen && focus.zone === 'sweettv_rail' ? focus.index : null;
  const focusedHeaderIndex =
    !activeModalOpen && focus.zone === 'sweettv_header' ? focus.index : null;
  const focusedChipIndex =
    !activeModalOpen && focus.zone === 'sweettv_chips' ? focus.index : null;
  const focusedItemIndex =
    !activeModalOpen && focus.zone === 'sweettv_grid' ? focus.index : null;

  const countText = isChannelsSection
    ? t(locale, 'sweettv.channelsCount', { n: sweettvItems.length })
    : `${sweettvItems.length}`;

  const emptyTitle =
    focus.sweettvSection === 'continue'
      ? t(locale, 'sweettv.noContinue')
      : focus.sweettvSection === 'favourites'
        ? t(locale, 'sweettv.noFavourites')
        : t(locale, 'youtube.emptyTitle');

  const hasActiveFilterOrQuery =
    (activeChipId !== '' && activeChipId !== 'all' && activeChipId !== '0') ||
    sweettvQuery.trim().length > 0;

  const vodEmptyCtaLabel = hasActiveFilterOrQuery
    ? getResetFilterLabel(locale)
    : focus.sweettvSection === 'continue' || focus.sweettvSection === 'favourites'
      ? undefined
      : t(locale, 'common.retry');

  const digitText =
    focus.digitJumpBuffer.length > 0
      ? t(locale, 'sweettv.channelNumber', { n: focus.digitJumpBuffer })
      : undefined;

  // Option A (Cinema): Movies, Series, Shows, Continue, Favourites, Search
  if (!isChannelsSection) {
    const cinemaItems: VodCinemaItem[] = sweettvItems.map((item) => {
      const metaParts = [
        item.year ? String(item.year) : '',
        item.imdb ? `IMDb ${item.imdb}` : '',
        item.durationMs ? formatDurationMs(item.durationMs) : '',
      ].filter(Boolean);
      return {
        id: item.id,
        title: item.title,
        subtitle: item.subtitle,
        description: item.description,
        posterUri: item.posterUri || undefined,
        bannerUri: item.bannerUri || undefined,
        metaText: metaParts.join(' · ') || item.subtitle,
        badgeText: item.imdb
          ? `IMDb ${item.imdb}`
          : item.year
            ? String(item.year)
            : undefined,
        isFavourite: Boolean(
          item.favourite ||
            favSet.has(`ch:${item.id}`) ||
            favSet.has(`vod:${item.id}`) ||
            favSet.has(`show:${item.id}`)
        ),
      };
    });

    const heroMetaParts = heroCandidate
      ? [
          heroCandidate.year ? String(heroCandidate.year) : '',
          heroCandidate.imdb ? `IMDb ${heroCandidate.imdb}` : '',
          heroCandidate.durationMs
            ? formatDurationMs(heroCandidate.durationMs)
            : '',
        ].filter(Boolean)
      : [];

    const vodHeroActions: HeroBannerAction[] | undefined =
      !showSkeleton && heroCandidate
        ? [
            {
              id: 'watch',
              label: t(locale, 'common.watch'),
              icon: 'play',
              variant: 'primary',
              accentColor: COLORS.white,
            },
            {
              id: 'from_start',
              label: t(locale, 'player.fromStart'),
              icon: 'replay',
              variant: 'secondary',
            },
            {
              id: 'fav',
              label: heroFavActive
                ? t(locale, 'sweettv.inFavourites')
                : t(locale, 'sweettv.addFavourite'),
              icon: heroFavActive ? 'starFilled' : 'star',
              variant: 'secondary',
            },
          ]
        : undefined;

    // KILL-10: Never repeat sectionTitle as badgeText over identical heroTitle
    const vodHeroBadge = miniPlayerActive
      ? t(locale, 'player.pipSingleDecoder')
      : heroCandidate && heroTitle !== sectionTitle
        ? sectionTitle
        : undefined;

    return (
      <VodCinemaTemplate
        railTitle={t(locale, 'sweettv.title')}
        railBrandMark="live-tv"
        railItems={railItems}
        activeRailId={focus.sweettvSection}
        focusedRailIndex={focusedRailIndex}
        railCollapsed={true}
        headerActions={headerActions}
        focusedHeaderIndex={focusedHeaderIndex}
        countText={countText}
        renderHero={
          showSkeleton
            ? () => (
                <SkeletonHero
                  width={VOD_CINEMA_STAGE_COLLAPSED_WIDTH}
                  height={VOD_CINEMA_HERO_HEIGHT}
                />
              )
            : undefined
        }
        hero={{
          title: heroTitle,
          synopsis: heroCandidate?.description || heroSubtitle,
          metaText: heroMetaParts.join(' · ') || undefined,
          badgeText: vodHeroBadge,
          imageUri: heroImage || undefined,
          actions: vodHeroActions,
        }}
        chips={normalizedChips}
        activeChipId={activeChipId}
        focusedChipIndex={focusedChipIndex}
        items={cinemaItems}
        focusedItemIndex={focusedItemIndex}
        scrollRow={focus.gridScrollRow}
        miniPlayerActive={miniPlayerActive}
        loading={sweettvLoading}
        settling={sweettvSettling}
        loadingText={t(locale, 'common.loading')}
        emptyState={{
          icon: SECTION_ICON_NAME[focus.sweettvSection],
          title: emptyTitle,
          ctaLabel: vodEmptyCtaLabel,
          ctaFocused: isFocused('sweettv_empty', 0),
        }}
        accentColor={COLORS.white}
        accentSoftColor={COLORS.accentIceSoft}
        renderOverlay={
          digitText
            ? () => (
                <View
                  style={{
                    position: 'absolute',
                    top: SAFE_MARGIN_V,
                    right: SAFE_MARGIN_H,
                    backgroundColor: COLORS.surfaceHover,
                    borderRadius: RADII.xl + 2,
                    paddingHorizontal: 32,
                    paddingVertical: 18,
                  }}
                >
                  <Text
                    maxLines={1}
                    style={{ ...TYPOGRAPHY.heroTitle, color: COLORS.accentIce }}
                  >
                    {digitText}
                  </Text>
                </View>
              )
            : undefined
        }
      />
    );
  }

  // Option C (Split EPG & Archive): TV Channels on #0E1117 with #A8C7FA active pill
  const archiveItems: TvArchiveItem[] = sweettvItems.map((item) => {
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
            Math.min(1, (clockNowMs - prog.startMs) / (prog.endMs - prog.startMs))
          )
        : 0;
    const timeRange = prog
      ? `${formatClockTime(prog.startMs)}–${formatClockTime(prog.endMs)}`
      : item.startMs
        ? formatClockTime(item.startMs)
        : item.subtitle;

    return {
      id: item.id,
      title: item.title,
      channelNumber: ch && !item.channelId ? ch.number : undefined,
      logoUri: (ch && !item.channelId ? ch.logoUri : item.posterUri) || undefined,
      programTitle: prog?.title ?? item.subtitle ?? item.title,
      subtitle: item.subtitle,
      timeRange,
      progressFraction: prog ? progFrac : undefined,
      archiveHours: ch?.archiveHours,
      isFavourite: Boolean(
        item.favourite ||
          favSet.has(`ch:${item.id}`) ||
          favSet.has(`vod:${item.id}`) ||
          favSet.has(`show:${item.id}`)
      ),
    };
  });

  const epgPrograms: TvArchiveProgramRow[] = heroChannel
    ? buildSplitEpgProgramRows(
        epgByChannel[heroChannel.id] ?? [],
        heroChannel,
        locale,
        clockNowMs,
        formatClockTime
      )
    : [];

  const epgTitle = heroChannel
    ? `${heroChannel.number}. ${heroChannel.title} · ${t(locale, 'sweettv.guide')}`
    : t(locale, 'sweettv.guide');

  const channelHeroActions: HeroBannerAction[] | undefined =
    !showSkeleton && heroChannel
      ? [
          {
            id: 'watch',
            label: t(locale, 'common.watch'),
            icon: 'play',
            variant: 'primary',
            accentColor: COLORS.accentIce,
          },
          ...(heroChannel.archiveHours > 0
            ? [
                {
                  id: 'from_start',
                  label: t(locale, 'player.fromStart'),
                  icon: 'replay' as IconName,
                  variant: 'secondary' as const,
                },
              ]
            : []),
          {
            id: 'guide',
            label: t(locale, 'sweettv.guide'),
            icon: 'guide',
            variant: 'secondary',
          },
        ]
      : undefined;

  const channelHeroBadge = isLivePreviewOn
    ? t(locale, 'common.live')
    : miniPlayerActive
      ? t(locale, 'player.pipSingleDecoder')
      : heroProg
        ? t(locale, 'common.live')
        : undefined;

  return (
    <TvArchiveTemplate
      railTitle={t(locale, 'sweettv.title')}
      railBrandMark="live-tv"
      railItems={railItems}
      activeRailId={focus.sweettvSection}
      focusedRailIndex={focusedRailIndex}
      railCollapsed={true}
      layoutMode="split"
      epgPrograms={epgPrograms}
      focusedProgramIndex={null}
      epgTitle={epgTitle}
      epgEmptyText={t(locale, 'sweettv.noProgramInfo')}
      headerActions={headerActions}
      guideAction={guideAction}
      focusedHeaderIndex={focusedHeaderIndex}
      countText={countText}
      hero={{
        title: heroTitle,
        subtitle: heroSubtitle,
        imageUri: heroImage || undefined,
        badgeText: channelHeroBadge,
        badgeActive: isLivePreviewOn || Boolean(heroProg),
        archiveLabel:
          heroChannel && heroChannel.archiveHours > 0
            ? `${t(locale, 'sweettv.archive')} · ${heroChannel.archiveHours}h`
            : undefined,
        actions: channelHeroActions,
      }}
      chips={normalizedChips}
      activeChipId={activeChipId}
      focusedChipIndex={focusedChipIndex}
      items={archiveItems}
      focusedItemIndex={focusedItemIndex}
      scrollRow={focus.gridScrollRow}
      miniPlayerActive={miniPlayerActive}
      loading={sweettvLoading}
      settling={sweettvSettling}
      loadingText={t(locale, 'common.loading')}
      emptyState={{
        icon: 'tv',
        title: emptyTitle,
        ctaLabel: t(locale, 'sweettv.allChannels'),
        ctaFocused: isFocused('sweettv_empty', 0),
      }}
      digitOverlay={digitText}
      accentColor={COLORS.accentIce}
      accentSoftColor={COLORS.accentIceSoft}
    />
  );
}
