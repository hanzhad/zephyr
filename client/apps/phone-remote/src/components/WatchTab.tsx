import React, { useEffect, useMemo, useRef, useState } from 'react';
import type {
  AbrCap,
  CatalogMetaOption,
  ChannelSummary,
  ClientCommand,
  EpgProgram,
  LocaleCode,
  QuickResumeCapsule,
  SystemStateSnapshot,
  VodCatalogItem,
} from '@tvos/protocol';
import {
  findProgramsAtPosition,
  formatClockTime,
  formatDurationMs,
  t,
} from '@tvos/protocol';
import type { EpgLocalStore } from '../epg-store.js';
import {
  BrandMarkSvg,
  SvgIcon,
  getVectorFallbackArtUri,
  isFallbackArtUri,
} from './SvgIcon.js';
import {
  buildCatalogCacheKey,
  filterVisibleChannels,
  formatResumeLabel,
  getLocalizedChannelTabs,
  getLocalizedSectionLabel,
  getPhoneCatalogFreshnessMs,
  isProgramArchiveExpired,
  needsVodDetailHydration,
  resolveNextUpForPhone,
  resolvePhoneImageUrl,
} from '../utils.js';

export interface CatalogSliceState {
  source: 'sweettv' | 'youtube';
  section: string;
  folderId?: string;
  filter?: string;
  sort?: string;
  query?: string;
  locale?: LocaleCode;
  qualityCap?: AbrCap;
  cacheKey?: string;
  items: VodCatalogItem[];
  total: number;
  offset: number;
  genres?: CatalogMetaOption[];
  sortModes?: CatalogMetaOption[];
  categories?: CatalogMetaOption[];
  fetchedAtMs?: number;
  stale?: boolean;
  revalidating?: boolean;
  requestId?: number;
}

export interface WatchContextState {
  source: 'sweettv' | 'youtube';
  section: string;
  sectionLabel: string;
  filter: string;
  sort: string;
  chips: CatalogMetaOption[];
}

export interface WatchTabProps {
  locale: LocaleCode;
  channels: readonly ChannelSummary[];
  system: SystemStateSnapshot;
  capsules: readonly QuickResumeCapsule[];
  epgStore: EpgLocalStore;
  epgVersion: number;
  catalog: CatalogSliceState | null;
  catalogVersion?: number;
  getCachedCatalog?: (cacheKey: string) => CatalogSliceState | null;
  vodDetailsById?: Readonly<Record<string, VodCatalogItem>>;
  baseHttpUrl?: string;
  resolveImageUrl?: (uri: string | undefined | null) => string;
  onWatchContextChange: (ctx: WatchContextState) => void;
  onExitToHome: () => void;
  onLoadCatalog: (cmd: Omit<Extract<ClientCommand, { type: 'LOAD_CATALOG' }>, 'type'>) => void;
  onLoadVodDetail?: (appId: 'sweettv' | 'youtube', itemId: string) => void;
  onSendText?: (text: string, submit?: boolean) => void;
  onSubscribeEpg: (channelId: string, fromMs: number, toMs: number) => void;
  onPlayChannel: (channelId: string, startTimestampMs?: number) => void;
  onPlayContent: (
    source: 'vod' | 'youtube',
    contentId: string,
    episodeId?: string,
    startOffsetMs?: number
  ) => void;
  onToggleFavourite: (favKey: string) => void;
  onSetActiveYtProfile: (profileId: string) => void;
  onOpenSettingsOnboarding: () => void;
}

type SweetSectionId =
  | 'channels'
  | 'movies'
  | 'series'
  | 'shows'
  | 'favourites'
  | 'continue';

type YtSectionId =
  | 'recommendations'
  | 'subscriptions'
  | 'watch_later'
  | 'history'
  | 'playlists'
  | 'trending'
  | 'search';

const SWEET_SECTIONS: ReadonlyArray<{ id: SweetSectionId; labelKey: Parameters<typeof t>[1] }> = [
  { id: 'channels', labelKey: 'sweettv.sectionChannels' },
  { id: 'movies', labelKey: 'sweettv.sectionMovies' },
  { id: 'series', labelKey: 'sweettv.sectionSeries' },
  { id: 'shows', labelKey: 'sweettv.sectionShows' },
  { id: 'favourites', labelKey: 'sweettv.sectionFavourites' },
  { id: 'continue', labelKey: 'sweettv.sectionContinue' },
];

const YT_SECTIONS: ReadonlyArray<{ id: YtSectionId; labelKey: Parameters<typeof t>[1] }> = [
  { id: 'recommendations', labelKey: 'youtube.sectionRecommendations' },
  { id: 'subscriptions', labelKey: 'youtube.sectionSubscriptions' },
  { id: 'watch_later', labelKey: 'youtube.sectionWatchLater' },
  { id: 'history', labelKey: 'youtube.sectionHistory' },
  { id: 'playlists', labelKey: 'youtube.sectionPlaylists' },
  { id: 'trending', labelKey: 'youtube.sectionTrending' },
  { id: 'search', labelKey: 'youtube.sectionSearch' },
];

function startOfLocalDayMs(ms: number): number {
  const d = new Date(ms);
  d.setHours(0, 0, 0, 0);
  return d.getTime();
}

export const WatchTab: React.FC<WatchTabProps> = ({
  locale,
  channels,
  system,
  capsules,
  epgStore,
  epgVersion,
  catalog,
  catalogVersion = 0,
  getCachedCatalog,
  vodDetailsById,
  baseHttpUrl,
  resolveImageUrl,
  onWatchContextChange,
  onExitToHome,
  onLoadCatalog,
  onLoadVodDetail,
  onSendText,
  onSubscribeEpg,
  onPlayChannel,
  onPlayContent,
  onToggleFavourite,
  onSetActiveYtProfile,
  onOpenSettingsOnboarding,
}) => {
  const [source, setSource] = useState<'sweettv' | 'youtube'>('sweettv');
  const [sweetSection, setSweetSection] = useState<SweetSectionId>('channels');
  const [sweetFilter, setSweetFilter] = useState<string>('main');
  const [sweetSort, setSweetSort] = useState<string>('popular');
  const [epgQuery, setEpgQuery] = useState<string>('');
  const [catalogQuery, setCatalogQuery] = useState<string>('');

  const [ytSection, setYtSection] = useState<YtSectionId>('recommendations');
  const [ytKindFilter, setYtKindFilter] = useState<string>('all');
  const [ytQuery, setYtQuery] = useState<string>('');
  const [ytFolderStack, setYtFolderStack] = useState<Array<{ id: string; title: string }>>([]);

  // Sheets
  const [guideChannel, setGuideChannel] = useState<ChannelSummary | null>(null);
  const [guideDayOffset, setGuideDayOffset] = useState<number>(0);
  const [selectedItem, setSelectedItem] = useState<VodCatalogItem | null>(null);
  const [selectedSeasonIdx, setSelectedSeasonIdx] = useState<number>(0);
  const [guideNotice, setGuideNotice] = useState<string | null>(null);

  const debounceRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const sendTextTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const [clockNowMs, setClockNowMs] = useState<number>(() => Date.now());
  const prevQueryRef = useRef<{ catalogQuery: string; ytQuery: string }>({
    catalogQuery: '',
    ytQuery: '',
  });

  useEffect(() => {
    const timer = setInterval(() => {
      setClockNowMs(Date.now());
    }, 30_000);
    return () => {
      clearInterval(timer);
      if (sendTextTimerRef.current !== null) {
        clearTimeout(sendTextTimerRef.current);
        sendTextTimerRef.current = null;
      }
    };
  }, []);

  const scheduleSendTextDraft = (text: string) => {
    if (!onSendText) return;
    if (sendTextTimerRef.current !== null) {
      clearTimeout(sendTextTimerRef.current);
    }
    sendTextTimerRef.current = setTimeout(() => {
      sendTextTimerRef.current = null;
      onSendText(text, false);
    }, 250);
  };

  const flushSendTextSubmit = (text: string) => {
    if (sendTextTimerRef.current !== null) {
      clearTimeout(sendTextTimerRef.current);
      sendTextTimerRef.current = null;
    }
    if (text.length > 0) {
      onSendText?.(text, true);
    }
  };

  const resolveImg = (
    uri: string | undefined | null,
    fallbackKind: 'live-tv' | 'video-stream' | 'cinema' = 'live-tv'
  ): string => {
    if (isFallbackArtUri(uri)) {
      return getVectorFallbackArtUri(fallbackKind, 64);
    }
    const resolved = resolveImageUrl
      ? resolveImageUrl(uri)
      : resolvePhoneImageUrl(uri, baseHttpUrl);
    return resolved || getVectorFallbackArtUri(fallbackKind, 64);
  };

  const handleImgError =
    (fallbackKind: 'live-tv' | 'video-stream' | 'cinema') =>
    (e: React.SyntheticEvent<HTMLImageElement>) => {
      const img = e.currentTarget;
      if (img.dataset.fallbackApplied === '1') return;
      img.dataset.fallbackApplied = '1';
      img.src = getVectorFallbackArtUri(fallbackKind, 64);
    };

  const currentFolder = ytFolderStack[ytFolderStack.length - 1];
  const currentCatalogKey = useMemo(
    () =>
      source === 'sweettv'
        ? buildCatalogCacheKey({
            appId: 'sweettv',
            section: sweetSection,
            chipId: sweetFilter,
            sortId: sweetSection === 'channels' ? '' : sweetSort,
            query: sweetSection === 'channels' ? '' : catalogQuery,
            locale,
            qualityCap: system.qualityCap,
          })
        : buildCatalogCacheKey({
            appId: 'youtube',
            section: ytSection,
            folderId: currentFolder?.id,
            chipId: ytKindFilter,
            query: ytQuery,
            locale,
            qualityCap: system.qualityCap,
          }),
    [
      source,
      sweetSection,
      sweetFilter,
      sweetSort,
      catalogQuery,
      ytSection,
      currentFolder?.id,
      ytKindFilter,
      ytQuery,
      locale,
      system.qualityCap,
    ]
  );

  const cachedCatalog = useMemo(() => {
    void catalogVersion;
    return getCachedCatalog ? getCachedCatalog(currentCatalogKey) : null;
  }, [getCachedCatalog, currentCatalogKey, catalogVersion]);

  const activeCatalog = useMemo(() => {
    if (cachedCatalog) return cachedCatalog;
    if (!catalog) return null;
    if (catalog.cacheKey !== undefined) {
      return catalog.cacheKey === currentCatalogKey ? catalog : null;
    }
    const expectedSection = source === 'sweettv' ? sweetSection : ytSection;
    const expectedFolder = source === 'youtube' ? (currentFolder?.id ?? '') : '';
    const expectedFilter = source === 'sweettv' ? sweetFilter : ytKindFilter;
    const expectedSort =
      source === 'sweettv' && sweetSection !== 'channels' ? sweetSort : '';
    const expectedQuery = (
      source === 'sweettv'
        ? sweetSection === 'channels'
          ? ''
          : catalogQuery
        : ytQuery
    ).trim();
    if (
      catalog.source === source &&
      catalog.section === expectedSection &&
      (catalog.folderId ?? '') === expectedFolder &&
      (catalog.filter === undefined || catalog.filter === expectedFilter) &&
      (catalog.sort === undefined || catalog.sort === expectedSort) &&
      (catalog.query === undefined || catalog.query === expectedQuery) &&
      (catalog.locale === undefined || catalog.locale === locale) &&
      (catalog.qualityCap === undefined || catalog.qualityCap === system.qualityCap)
    ) {
      return catalog;
    }
    return null;
  }, [
    cachedCatalog,
    catalog,
    currentCatalogKey,
    source,
    sweetSection,
    ytSection,
    currentFolder?.id,
    sweetFilter,
    ytKindFilter,
    sweetSort,
    catalogQuery,
    ytQuery,
    locale,
    system.qualityCap,
  ]);

  const metaBySectionLocaleRef = useRef<
    Map<
      string,
      {
        genres?: CatalogMetaOption[];
        sortModes?: CatalogMetaOption[];
        categories?: CatalogMetaOption[];
      }
    >
  >(new Map());
  const metaKey = `${source}:${source === 'sweettv' ? sweetSection : ytSection}:${locale}`;
  if (activeCatalog) {
    metaBySectionLocaleRef.current.set(metaKey, {
      genres: activeCatalog.genres,
      sortModes: activeCatalog.sortModes,
      categories: activeCatalog.categories,
    });
  }
  const activeMeta = activeCatalog ?? metaBySectionLocaleRef.current.get(metaKey);

  // Load catalog on source/section/filter/sort/folder change; skip when cached or using WELCOME channels
  useEffect(() => {
    if (debounceRef.current !== null) {
      clearTimeout(debounceRef.current);
      debounceRef.current = null;
    }

    const queryChanged =
      prevQueryRef.current.catalogQuery !== catalogQuery ||
      prevQueryRef.current.ytQuery !== ytQuery;
    prevQueryRef.current = { catalogQuery, ytQuery };

    if (source === 'sweettv' && sweetSection === 'channels') {
      const hasActiveFilter = sweetFilter !== 'main' && sweetFilter !== 'all';
      if (!hasActiveFilter) {
        return;
      }
    }

    if (cachedCatalog) {
      const targetSec = source === 'sweettv' ? sweetSection : ytSection;
      const { freshMs } = getPhoneCatalogFreshnessMs(source, targetSec);
      const age = Math.max(0, Date.now() - (cachedCatalog.fetchedAtMs ?? 0));
      if (freshMs > 0 && age < freshMs) {
        return;
      }
    }

    const runLoad = () => {
      if (source === 'sweettv') {
        if (sweetSection === 'channels') {
          onLoadCatalog({
            source: 'sweettv',
            section: 'channels',
            filter: sweetFilter,
            limit: 50,
          });
        } else {
          onLoadCatalog({
            source: 'sweettv',
            section: sweetSection,
            filter: sweetFilter,
            sort: sweetSort,
            query: catalogQuery.trim() || undefined,
            limit: 50,
          });
        }
      } else {
        onLoadCatalog({
          source: 'youtube',
          section: ytSection,
          folderId: currentFolder?.id,
          filter: ytKindFilter,
          searchKind:
            ytKindFilter === 'all'
              ? undefined
              : (ytKindFilter as 'video' | 'channel' | 'playlist' | 'live'),
          query: ytQuery.trim() || undefined,
          limit: 50,
        });
      }
    };

    if (!queryChanged) {
      runLoad();
      return;
    }

    const delayMs =
      source === 'sweettv' && (sweetSection === 'movies' || sweetSection === 'series')
        ? 280
        : 120;
    debounceRef.current = setTimeout(runLoad, delayMs);
    return () => {
      if (debounceRef.current !== null) {
        clearTimeout(debounceRef.current);
        debounceRef.current = null;
      }
    };
  }, [
    locale,
    system.qualityCap,
    source,
    sweetSection,
    sweetFilter,
    sweetSort,
    catalogQuery,
    ytSection,
    ytKindFilter,
    ytQuery,
    currentFolder?.id,
    cachedCatalog,
    onLoadCatalog,
  ]);

  const channelTabs = useMemo(
    () => getLocalizedChannelTabs(locale),
    [locale]
  );

  // Publish active context for Remote Touch Bar with localized sectionLabel and chips
  useEffect(() => {
    const chips: CatalogMetaOption[] =
      source === 'sweettv'
        ? sweetSection === 'channels'
          ? channelTabs
          : (activeMeta?.genres ?? [])
        : (activeMeta?.categories ?? []);

    const section = source === 'sweettv' ? sweetSection : ytSection;
    const sectionLabel = getLocalizedSectionLabel(locale, source, section);

    onWatchContextChange({
      source,
      section,
      sectionLabel,
      filter: source === 'sweettv' ? sweetFilter : ytKindFilter,
      sort: sweetSort,
      chips,
    });
  }, [
    source,
    sweetSection,
    sweetFilter,
    sweetSort,
    ytSection,
    ytKindFilter,
    channelTabs,
    activeMeta?.genres,
    activeMeta?.categories,
    locale,
    onWatchContextChange,
  ]);

  const favSet = useMemo(() => new Set(system.favourites), [system.favourites]);

  const visibleChannels = useMemo(
    () => filterVisibleChannels(channels, system.qualityCap),
    [channels, system.qualityCap]
  );

  // Local-first IndexedDB EPG search (< 5ms synchronous)
  const epgSearchResult = useMemo(() => {
    void epgVersion; // re-evaluate when EPG store updates
    if (!epgQuery.trim()) return null;
    return epgStore.search(epgQuery, 30);
  }, [epgQuery, epgStore, epgVersion]);

  const filteredChannels = useMemo(() => {
    if (sweetFilter === 'all') return visibleChannels;
    return visibleChannels.filter((ch) => ch.categories?.includes(sweetFilter));
  }, [visibleChannels, sweetFilter]);

  const nowMs = clockNowMs;
  const guidePrograms = useMemo(() => {
    void epgVersion;
    if (!guideChannel) return [];
    const list = epgStore.getProgramsForChannel(guideChannel.id);
    const todayStart = startOfLocalDayMs(nowMs);
    const dayStart = todayStart + guideDayOffset * 86_400_000;
    const dayEnd = dayStart + 86_400_000;
    return list.filter((p) => p.endMs >= dayStart && p.startMs < dayEnd);
  }, [guideChannel, guideDayOffset, epgStore, epgVersion, nowMs]);

  const guideDayTabs = useMemo(() => {
    const days: Array<{ offset: number; label: string }> = [];
    const todayStart = startOfLocalDayMs(nowMs);
    const archiveDays = Math.max(
      0,
      Math.min(7, Math.floor((guideChannel?.archiveHours ?? 0) / 24))
    );
    for (let offset = -archiveDays; offset <= 3; offset += 1) {
      let label: string;
      if (offset === -1) label = t(locale, 'common.yesterday');
      else if (offset === 0) label = t(locale, 'common.today');
      else if (offset === 1) label = t(locale, 'common.tomorrow');
      else {
        const d = new Date(todayStart + offset * 86_400_000);
        label = `${String(d.getDate()).padStart(2, '0')}.${String(d.getMonth() + 1).padStart(2, '0')}`;
      }
      days.push({ offset, label });
    }
    return days;
  }, [locale, nowMs, guideChannel?.archiveHours]);

  const openChannelGuide = (ch: ChannelSummary) => {
    setGuideChannel(ch);
    setGuideDayOffset(0);
    setGuideNotice(null);
    const now = Date.now();
    onSubscribeEpg(ch.id, now - 7 * 86_400_000, now + 3 * 86_400_000);
  };

  const openItemDetail = (item: VodCatalogItem) => {
    const latest = vodDetailsById?.[item.id] ?? item;
    setSelectedItem(latest);
    setSelectedSeasonIdx(0);
    if (needsVodDetailHydration(source, latest)) {
      onLoadVodDetail?.(source, latest.id);
    }
  };

  const activeSelectedItem = selectedItem
    ? (vodDetailsById?.[selectedItem.id] ?? selectedItem)
    : null;

  const handleCapsuleRestore = (capsule: QuickResumeCapsule) => {
    if (capsule.appId === 'sweettv') {
      setSource('sweettv');
      if (
        capsule.section === 'channels' ||
        capsule.section === 'movies' ||
        capsule.section === 'series' ||
        capsule.section === 'shows' ||
        capsule.section === 'favourites' ||
        capsule.section === 'continue'
      ) {
        setSweetSection(capsule.section);
      }
      setSweetFilter(capsule.filter || 'main');
      if (capsule.mediaRef?.kind === 'channel') {
        onPlayChannel(capsule.mediaRef.id);
      } else if (capsule.mediaRef?.kind === 'archive') {
        onPlayChannel(capsule.mediaRef.id, capsule.mediaRef.positionMs);
      } else if (capsule.mediaRef?.kind === 'vod') {
        onPlayContent('vod', capsule.mediaRef.id, undefined, capsule.mediaRef.positionMs);
      }
    } else {
      setSource('youtube');
      if (capsule.mediaRef) {
        onPlayContent('youtube', capsule.mediaRef.id, undefined, capsule.mediaRef.positionMs);
      }
    }
  };

  return (
    <div className="pr-tab-page" data-testid="watch-tab">
      {/* Compact 2-Row App & Quick Resume Bar */}
      <section className="pr-quick-bar" data-testid="watch-quick-bar">
        <div className="pr-source-bar">
          <div className="pr-source-switch" role="tablist">
            <button
              type="button"
              role="tab"
              aria-selected={source === 'sweettv'}
              data-testid="source-sweettv-btn"
              className={`pr-source-btn ${source === 'sweettv' ? 'pr-source-btn--active' : ''}`}
              onClick={() => setSource('sweettv')}
            >
              <BrandMarkSvg name="live-tv" size={16} />
              <span>{t(locale, 'sweettv.title')}</span>
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={source === 'youtube'}
              data-testid="source-youtube-btn"
              className={`pr-source-btn ${source === 'youtube' ? 'pr-source-btn--active-yt' : ''}`}
              onClick={() => setSource('youtube')}
            >
              <BrandMarkSvg name="video-stream" size={16} />
              <span>{t(locale, 'youtube.title')}</span>
            </button>
          </div>
          <button
            type="button"
            className="pr-mini-btn"
            data-testid="watch-home-btn"
            aria-label={t(locale, 'remote.keyHome')}
            onClick={onExitToHome}
          >
            <SvgIcon name="home" size={16} />
          </button>
        </div>

        {capsules.length > 0 && (
          <div className="pr-capsule-row" data-testid="watch-quick-resume-row">
            {capsules.slice(0, 4).map((cap) => (
              <button
                key={`${cap.appId}_${cap.section}`}
                type="button"
                className="pr-capsule"
                data-testid={`quick-resume-${cap.appId}`}
                onClick={() => handleCapsuleRestore(cap)}
              >
                {cap.snapshotUri && (
                  <img
                    className="pr-capsule__img"
                    src={resolveImg(cap.snapshotUri)}
                    alt={cap.appId}
                  />
                )}
                <div className="pr-capsule__text">
                  <span className="pr-capsule__app">
                    {cap.appId === 'sweettv' ? t(locale, 'sweettv.title') : t(locale, 'youtube.title')}
                  </span>
                  <span className="pr-capsule__sub">
                    {getLocalizedSectionLabel(locale, cap.appId, cap.section)}
                  </span>
                </div>
              </button>
            ))}
          </div>
        )}
      </section>

      {/* SWEET.TV Browse */}
      {source === 'sweettv' && (
        <div className="pr-browse">
          <div className="pr-tab-grid pr-tab-grid--scroll" data-testid="sweettv-section-grid">
            {SWEET_SECTIONS.map((sec) => (
              <button
                key={sec.id}
                type="button"
                data-testid={`sweettv-sec-${sec.id}`}
                className={`pr-chip ${sweetSection === sec.id ? 'pr-chip--active' : ''}`}
                onClick={() => {
                  setSweetSection(sec.id);
                  setSweetFilter(sec.id === 'channels' ? 'main' : 'all');
                }}
              >
                {t(locale, sec.labelKey)}
              </button>
            ))}
          </div>

          {/* Sticky Search: IndexedDB EPG Search on Channels, Catalog Search on VOD */}
          {sweetSection === 'channels' ? (
            <form
              className="pr-search-wrap"
              onSubmit={(e) => {
                e.preventDefault();
                flushSendTextSubmit(epgQuery);
              }}
            >
              <div className="pr-search-field">
                <SvgIcon name="search" size={15} className="pr-search-field__icon" />
                <input
                  type="search"
                  className="pr-input pr-input--with-icon"
                  data-testid="epg-search-input"
                  maxLength={160}
                  value={epgQuery}
                  onChange={(e) => {
                    const next = e.target.value;
                    setEpgQuery(next);
                    scheduleSendTextDraft(next);
                  }}
                  placeholder={t(locale, 'sweettv.searchPrompt')}
                  aria-label={t(locale, 'sweettv.searchPrompt')}
                />
              </div>
              {epgSearchResult && (
                <span className="pr-timing-pill" data-testid="epg-search-timing">
                  {t(locale, 'sweettv.epgSearchTiming', {
                    count: epgSearchResult.totalCount,
                    ms: epgSearchResult.durationMs,
                  })}
                </span>
              )}
            </form>
          ) : (
            <form
              className="pr-search-wrap"
              onSubmit={(e) => {
                e.preventDefault();
                flushSendTextSubmit(catalogQuery);
                if (debounceRef.current !== null) {
                  clearTimeout(debounceRef.current);
                  debounceRef.current = null;
                }
                if (!cachedCatalog) {
                  onLoadCatalog({
                    source: 'sweettv',
                    section: sweetSection,
                    filter: sweetFilter,
                    sort: sweetSort,
                    query: catalogQuery.trim() || undefined,
                    limit: 50,
                  });
                }
              }}
            >
              <div className="pr-search-field">
                <SvgIcon name="search" size={15} className="pr-search-field__icon" />
                <input
                  type="search"
                  className="pr-input pr-input--with-icon"
                  data-testid="sweettv-catalog-search"
                  maxLength={160}
                  value={catalogQuery}
                  onChange={(e) => {
                    const next = e.target.value;
                    setCatalogQuery(next);
                    scheduleSendTextDraft(next);
                  }}
                  placeholder={t(locale, 'common.search')}
                  aria-label={t(locale, 'common.search')}
                />
              </div>
            </form>
          )}

          {/* Filter Chips */}
          {sweetSection === 'channels' ? (
            <div className="pr-chip-grid pr-chip-grid--scroll" data-testid="channel-tabs-grid">
              {channelTabs.map((tab) => (
                <button
                  key={tab.id}
                  type="button"
                  data-testid={`channel-tab-${tab.id}`}
                  className={`pr-chip pr-chip--sm ${sweetFilter === tab.id ? 'pr-chip--accent' : ''}`}
                  onClick={() => setSweetFilter(tab.id)}
                >
                  {tab.label}
                </button>
              ))}
            </div>
          ) : (
            <div className="pr-chip-grid pr-chip-grid--scroll" data-testid="vod-filter-grid">
              {(activeMeta?.genres ?? []).map((g, idx) => {
                const sectionAllLabel =
                  sweetSection === 'series'
                    ? locale === 'uk'
                      ? 'Усі серіали'
                      : locale === 'en'
                        ? 'All series'
                        : 'Все сериалы'
                    : sweetSection === 'shows'
                      ? locale === 'uk'
                        ? 'Усі шоу'
                        : locale === 'en'
                          ? 'All shows'
                          : 'Все шоу'
                      : null;
                const isAllChip =
                  g.id === 'all' ||
                  g.id === '0' ||
                  g.id === '' ||
                  (idx === 0 && /все фильмы|усі фільми|всі фільми|all movies/i.test(g.label));
                const chipLabel = sectionAllLabel && isAllChip ? sectionAllLabel : g.label;
                return (
                <button
                  key={g.id}
                  type="button"
                  data-testid={`genre-chip-${g.id}`}
                  className={`pr-chip pr-chip--sm ${sweetFilter === g.id ? 'pr-chip--accent' : ''}`}
                  onClick={() => setSweetFilter(g.id)}
                >
                  {chipLabel}
                </button>
                );
              })}
              {(activeMeta?.sortModes ?? []).map((s) => (
                <button
                  key={`sort_${s.id}`}
                  type="button"
                  data-testid={`sort-chip-${s.id}`}
                  className={`pr-chip pr-chip--sm ${sweetSort === s.id ? 'pr-chip--gold' : ''}`}
                  onClick={() => setSweetSort(s.id)}
                >
                  {s.label}
                </button>
              ))}
            </div>
          )}

          {/* EPG Search Results View */}
          {sweetSection === 'channels' && epgSearchResult ? (
            <div className="pr-list" data-testid="epg-search-results">
              {epgSearchResult.channels.map((ch) => (
                <div key={ch.id} className="pr-channel-row">
                  <button
                    type="button"
                    className="pr-channel-row__main"
                    onClick={() => onPlayChannel(ch.id)}
                  >
                    <img
                      className="pr-channel-row__logo"
                      src={resolveImg(ch.logoUri, 'live-tv')}
                      alt={ch.title}
                      onError={handleImgError('live-tv')}
                    />
                    <div className="pr-channel-row__info">
                      <div className="pr-channel-row__title">
                        {ch.number}. {ch.title}
                      </div>
                      <div className="pr-channel-row__sub">
                        {ch.archiveHours > 0
                          ? `${t(locale, 'sweettv.archive')} · ${ch.archiveHours}h`
                          : t(locale, 'sweettv.noArchive')}
                      </div>
                    </div>
                  </button>
                  <button
                    type="button"
                    className="pr-mini-btn"
                    aria-label={t(locale, 'sweettv.guide')}
                    onClick={() => openChannelGuide(ch)}
                  >
                    <SvgIcon name="guide" size={16} />
                  </button>
                </div>
              ))}

              {epgSearchResult.programs.map(({ program, channel }) => {
                const isFuture = program.startMs > nowMs;
                const isExpired = !isFuture && isProgramArchiveExpired(program, channel, nowMs);
                return (
                  <button
                    key={program.id}
                    type="button"
                    className={`pr-epg-hit ${isExpired ? 'pr-epg-hit--dim' : ''}`}
                    disabled={isFuture || isExpired}
                    onClick={() => {
                      if (!isFuture && !isExpired) {
                        onPlayChannel(program.channelId, program.startMs);
                      }
                    }}
                  >
                    <div className="pr-epg-hit__time">
                      {formatClockTime(program.startMs)}
                    </div>
                    <div className="pr-epg-hit__body">
                      <div className="pr-epg-hit__title">{program.title}</div>
                      <div className="pr-epg-hit__sub">
                        {channel?.title ?? program.channelId}
                        {isExpired ? ` · ${t(locale, 'sweettv.noArchive')}` : ''}
                        {isFuture ? ` · ${t(locale, 'common.soon')}` : ''}
                      </div>
                    </div>
                  </button>
                );
              })}
            </div>
          ) : sweetSection === 'channels' ? (
            /* Channel List */
            <div className="pr-list" data-testid="channel-list">
              {filteredChannels.map((ch) => {
                const isFav = favSet.has(`ch:${ch.id}`) || Boolean(ch.favourite);
                const chPrograms = epgStore.getProgramsForChannel(ch.id);
                const { currentProgram } = findProgramsAtPosition(chPrograms, ch.id, nowMs);
                const progPct =
                  currentProgram && currentProgram.endMs > currentProgram.startMs
                    ? Math.max(
                        0,
                        Math.min(
                          100,
                          Math.round(
                            ((nowMs - currentProgram.startMs) /
                              (currentProgram.endMs - currentProgram.startMs)) *
                              100
                          )
                        )
                      )
                    : null;
                return (
                  <div key={ch.id} className="pr-channel-row" data-testid={`channel-row-${ch.id}`}>
                    <button
                      type="button"
                      className="pr-channel-row__main"
                      onClick={() => onPlayChannel(ch.id)}
                    >
                      <img
                        className="pr-channel-row__logo"
                        src={resolveImg(ch.logoUri, 'live-tv')}
                        alt={ch.title}
                        onError={handleImgError('live-tv')}
                      />
                      <div className="pr-channel-row__info">
                        <div className="pr-channel-row__title">
                          {ch.number}. {ch.title}
                        </div>
                        {currentProgram && (
                          <div className="pr-channel-row__prog">
                            {currentProgram.title} · {formatClockTime(currentProgram.startMs)}–{formatClockTime(currentProgram.endMs)}
                          </div>
                        )}
                        {progPct !== null && (
                          <div className="pr-channel-row__progress" aria-hidden="true">
                            <div
                              className="pr-channel-row__progress-fill"
                              style={{ width: `${progPct}%` }}
                            />
                          </div>
                        )}
                        <div className="pr-channel-row__sub">
                          {ch.archiveHours > 0
                            ? `${t(locale, 'sweettv.archive')} · ${ch.archiveHours}h`
                            : t(locale, 'sweettv.noArchive')}
                        </div>
                      </div>
                    </button>
                    <button
                      type="button"
                      className={`pr-mini-btn ${isFav ? 'pr-mini-btn--fav' : ''}`}
                      data-testid={`fav-ch-${ch.id}`}
                      aria-label={
                        isFav ? t(locale, 'sweettv.inFavourites') : t(locale, 'sweettv.addFavourite')
                      }
                      onClick={() => onToggleFavourite(`ch:${ch.id}`)}
                    >
                      <SvgIcon name={isFav ? 'star-filled' : 'star'} size={16} />
                    </button>
                    <button
                      type="button"
                      className="pr-mini-btn"
                      data-testid={`open-guide-${ch.id}`}
                      aria-label={t(locale, 'sweettv.guide')}
                      onClick={() => openChannelGuide(ch)}
                    >
                      <SvgIcon name="guide" size={16} />
                    </button>
                  </div>
                );
              })}
            </div>
          ) : (
            /* VOD / Series / Shows / Favourites / Continue Grid */
            <div className="pr-card-grid" data-testid="sweettv-vod-grid">
              {(activeCatalog?.source === 'sweettv' ? activeCatalog.items : []).map((item) => {
                const favPrefix =
                  item.kind === 'show_tv' || item.kind === 'show_vod' ? 'show:' : 'vod:';
                const isFav = favSet.has(`${favPrefix}${item.id}`) || Boolean(item.favourite);
                return (
                  <div key={item.id} className="pr-media-card" data-testid={`vod-card-${item.id}`}>
                    <button
                      type="button"
                      className="pr-media-card__btn"
                      onClick={() => openItemDetail(item)}
                    >
                      <img
                        className="pr-media-card__poster"
                        src={resolveImg(item.posterUri, 'cinema')}
                        alt={item.title}
                        onError={handleImgError('cinema')}
                      />
                      <div className="pr-media-card__title">{item.title}</div>
                      {item.subtitle && (
                        <div className="pr-media-card__sub">{item.subtitle}</div>
                      )}
                    </button>
                    <button
                      type="button"
                      className={`pr-card-fav ${isFav ? 'pr-card-fav--on' : ''}`}
                      aria-label={t(locale, 'sweettv.addFavourite')}
                      onClick={() => onToggleFavourite(`${favPrefix}${item.id}`)}
                    >
                      <SvgIcon name={isFav ? 'star-filled' : 'star'} size={16} />
                    </button>
                  </div>
                );
              })}
              {activeCatalog === null && (
                <div className="pr-empty-note" data-testid="catalog-loading">
                  {t(locale, 'common.loading')}
                </div>
              )}
              {activeCatalog?.source === 'sweettv' && activeCatalog.items.length === 0 && (
                <div className="pr-empty-note">
                  {sweetSection === 'continue'
                    ? t(locale, 'sweettv.noContinue')
                    : sweetSection === 'favourites'
                      ? t(locale, 'sweettv.noFavourites')
                      : t(locale, 'youtube.emptyTitle')}
                </div>
              )}
            </div>
          )}
        </div>
      )}

      {/* YouTube Browse */}
      {source === 'youtube' && (
        <div className="pr-browse" data-testid="youtube-browse">
          {!system.ytKeysConfigured && (
            <button
              type="button"
              className="pr-notice-card"
              onClick={onOpenSettingsOnboarding}
            >
              <strong>{t(locale, 'youtube.needKeyTitle')}</strong>
              <span>{t(locale, 'youtube.needKeySub')}</span>
            </button>
          )}
          {!system.ytSignedIn && (
            <button
              type="button"
              className="pr-notice-card"
              onClick={onOpenSettingsOnboarding}
            >
              <strong>{t(locale, 'youtube.signInTitle')}</strong>
              <span>{t(locale, 'youtube.signInSub')}</span>
            </button>
          )}
          {system.ytHasChannel === 'no' && (
            <div className="pr-notice-card">
              <strong>{t(locale, 'youtube.noChannelTitle')}</strong>
              <span>{t(locale, 'youtube.noChannelSub')}</span>
            </div>
          )}

          {/* Profile Switcher */}
          {system.ytProfiles && system.ytProfiles.length > 0 && (
            <div className="pr-chip-grid pr-chip-grid--scroll">
              {system.ytProfiles.map((prof) => (
                <button
                  key={prof.id}
                  type="button"
                  className={`pr-chip pr-chip--sm ${
                    system.activeYtProfileId === prof.id ? 'pr-chip--active' : ''
                  }`}
                  onClick={() => onSetActiveYtProfile(prof.id)}
                >
                  {prof.name}
                </button>
              ))}
            </div>
          )}

          <div className="pr-tab-grid pr-tab-grid--scroll" data-testid="yt-section-grid">
            {YT_SECTIONS.map((sec) => (
              <button
                key={sec.id}
                type="button"
                data-testid={`yt-sec-${sec.id}`}
                className={`pr-chip ${ytSection === sec.id ? 'pr-chip--active' : ''}`}
                onClick={() => {
                  setYtSection(sec.id);
                  setYtFolderStack([]);
                }}
              >
                {t(locale, sec.labelKey)}
              </button>
            ))}
          </div>

          <form
            className="pr-search-wrap"
            onSubmit={(e) => {
              e.preventDefault();
              flushSendTextSubmit(ytQuery);
              if (debounceRef.current !== null) {
                clearTimeout(debounceRef.current);
                debounceRef.current = null;
              }
              if (!cachedCatalog) {
                onLoadCatalog({
                  source: 'youtube',
                  section: ytSection,
                  folderId: currentFolder?.id,
                  filter: ytKindFilter,
                  searchKind:
                    ytKindFilter === 'all'
                      ? undefined
                      : (ytKindFilter as 'video' | 'channel' | 'playlist' | 'live'),
                  query: ytQuery.trim() || undefined,
                  limit: 50,
                });
              }
            }}
          >
            <div className="pr-search-field">
              <SvgIcon name="search" size={15} className="pr-search-field__icon" />
              <input
                type="search"
                className="pr-input pr-input--with-icon"
                data-testid="yt-search-input"
                maxLength={160}
                value={ytQuery}
                onChange={(e) => {
                  const next = e.target.value;
                  setYtQuery(next);
                  scheduleSendTextDraft(next);
                }}
                placeholder={t(locale, 'common.search')}
                aria-label={t(locale, 'common.search')}
              />
            </div>
          </form>

          <div className="pr-chip-grid pr-chip-grid--scroll" data-testid="yt-kind-grid">
            {(
              [
                { id: 'all', key: 'common.all' },
                { id: 'video', key: 'youtube.kindVideo' },
                { id: 'playlist', key: 'youtube.kindPlaylist' },
                { id: 'channel', key: 'youtube.kindChannel' },
                { id: 'live', key: 'youtube.kindLive' },
              ] as const
            ).map((k) => (
              <button
                key={k.id}
                type="button"
                className={`pr-chip pr-chip--sm ${ytKindFilter === k.id ? 'pr-chip--accent' : ''}`}
                onClick={() => setYtKindFilter(k.id)}
              >
                {t(locale, k.key)}
              </button>
            ))}
          </div>

          {ytFolderStack.length > 0 && (
            <button
              type="button"
              className="pr-pill-btn"
              onClick={() => setYtFolderStack((prev) => prev.slice(0, -1))}
            >
              <SvgIcon name="back" size={15} />
              <span>
                {t(locale, 'common.back')} ({ytFolderStack[ytFolderStack.length - 1].title})
              </span>
            </button>
          )}

          <div className="pr-list" data-testid="yt-list">
            {(activeCatalog?.source === 'youtube' ? activeCatalog.items : []).map((item) => {
              const isFolder =
                item.kind === 'youtube_playlist' || item.kind === 'youtube_channel';
              const resume = system.resumePositions[`youtube:${item.id}`];
              return (
                <button
                  key={item.id}
                  type="button"
                  className="pr-yt-row"
                  onClick={() => {
                    if (isFolder) {
                      setYtFolderStack((prev) => [
                        ...prev,
                        { id: item.id, title: item.title },
                      ]);
                    } else {
                      openItemDetail(item);
                    }
                  }}
                >
                  <img
                    className="pr-yt-row__thumb"
                    src={resolveImg(item.posterUri, 'video-stream')}
                    alt={item.title}
                    onError={handleImgError('video-stream')}
                  />
                  <div className="pr-yt-row__info">
                    <div className="pr-yt-row__title">{item.title}</div>
                    <div className="pr-yt-row__sub">
                      {item.channelTitle ?? item.subtitle ?? ''}
                      {item.durationMs ? ` · ${formatDurationMs(item.durationMs)}` : ''}
                      {resume && resume.positionMs > 0
                        ? ` · ${formatResumeLabel(resume.positionMs)}`
                        : ''}
                    </div>
                  </div>
                </button>
              );
            })}
            {activeCatalog === null && (
              <div className="pr-empty-note" data-testid="yt-catalog-loading">
                {t(locale, 'common.loading')}
              </div>
            )}
          </div>
        </div>
      )}

      {/* 7-Day Channel Guide Sheet */}
      {guideChannel && (
        <div
          className="pr-sheet-backdrop"
          data-testid="channel-guide-backdrop"
          onClick={() => setGuideChannel(null)}
        >
          <section
            className="pr-sheet pr-sheet--tall"
            role="dialog"
            aria-modal="true"
            data-testid="channel-guide-sheet"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="pr-sheet__handle" />
            <div className="pr-guide-head">
              <img
                className="pr-channel-row__logo"
                src={resolveImg(guideChannel.logoUri)}
                alt={guideChannel.title}
              />
              <div>
                <h3 className="pr-guide-title">
                  {guideChannel.number}. {guideChannel.title}
                </h3>
                <div className="pr-guide-sub">{t(locale, 'sweettv.guide')}</div>
              </div>
              <button
                type="button"
                className="pr-mini-btn"
                onClick={() => onPlayChannel(guideChannel.id)}
              >
                {t(locale, 'common.live')}
              </button>
            </div>

            <div className="pr-chip-grid pr-chip-grid--scroll">
              {guideDayTabs.map((d) => (
                <button
                  key={d.offset}
                  type="button"
                  className={`pr-chip pr-chip--sm ${
                    guideDayOffset === d.offset ? 'pr-chip--accent' : ''
                  }`}
                  onClick={() => setGuideDayOffset(d.offset)}
                >
                  {d.label}
                </button>
              ))}
            </div>

            {guideNotice && (
              <div className="pr-toast-inline" data-testid="guide-notice">
                {guideNotice}
              </div>
            )}

            <div className="pr-guide-list">
              {guidePrograms.map((prog: EpgProgram) => {
                const isLiveNow = prog.startMs <= nowMs && nowMs < prog.endMs;
                const isFuture = prog.startMs > nowMs;
                const isExpired =
                  !isFuture &&
                  !isLiveNow &&
                  isProgramArchiveExpired(prog, guideChannel, nowMs);
                return (
                  <button
                    key={prog.id}
                    type="button"
                    data-testid={`guide-row-${prog.id}`}
                    className={`pr-epg-hit ${isExpired ? 'pr-epg-hit--dim' : ''} ${
                      isLiveNow ? 'pr-epg-hit--live' : ''
                    }`}
                    onClick={() => {
                      if (isFuture) {
                        setGuideNotice(t(locale, 'common.soon'));
                        return;
                      }
                      if (isExpired) {
                        setGuideNotice(t(locale, 'sweettv.noArchive'));
                        return;
                      }
                      if (isLiveNow) {
                        onPlayChannel(guideChannel.id);
                      } else {
                        onPlayChannel(guideChannel.id, prog.startMs);
                      }
                      setGuideChannel(null);
                    }}
                  >
                    <div className="pr-epg-hit__time">
                      {formatClockTime(prog.startMs)}
                    </div>
                    <div className="pr-epg-hit__body">
                      <div className="pr-epg-hit__title">{prog.title}</div>
                      <div className="pr-epg-hit__sub">
                        {isLiveNow
                          ? t(locale, 'common.live')
                          : isFuture
                            ? t(locale, 'common.soon')
                            : isExpired
                              ? t(locale, 'sweettv.noArchive')
                              : t(locale, 'sweettv.archive')}
                      </div>
                    </div>
                  </button>
                );
              })}
              {guidePrograms.length === 0 && (
                <div className="pr-empty-note">{t(locale, 'sweettv.noProgramInfo')}</div>
              )}
            </div>

            <button
              type="button"
              className="pr-action-pill pr-action-pill--full pr-action-pill--close"
              onClick={() => setGuideChannel(null)}
            >
              {t(locale, 'common.close')}
            </button>
          </section>
        </div>
      )}

      {/* VOD / Series / Show / YouTube Play Sheet */}
      {activeSelectedItem && (
        <div
          className="pr-sheet-backdrop"
          data-testid="detail-backdrop"
          onClick={() => setSelectedItem(null)}
        >
          <section
            className="pr-sheet pr-sheet--tall"
            role="dialog"
            aria-modal="true"
            data-testid="detail-sheet"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="pr-sheet__handle" />
            <div className="pr-detail-head">
              <img
                className="pr-detail-poster"
                src={resolveImg(activeSelectedItem.posterUri)}
                alt={activeSelectedItem.title}
              />
              <div className="pr-detail-info">
                <h3 className="pr-detail-title">{activeSelectedItem.title}</h3>
                <div className="pr-detail-meta">
                  {[
                    activeSelectedItem.year,
                    activeSelectedItem.imdb ? `IMDb ${activeSelectedItem.imdb}` : null,
                    activeSelectedItem.channelTitle,
                  ]
                    .filter(Boolean)
                    .join(' · ')}
                </div>
                {activeSelectedItem.description && (
                  <p className="pr-detail-desc" data-testid="detail-description">
                    {activeSelectedItem.description}
                  </p>
                )}
              </div>
            </div>

            {activeSelectedItem.kind === 'youtube_video' ? (
              <div className="pr-detail-actions">
                {system.resumePositions[`youtube:${activeSelectedItem.id}`]?.positionMs ? (
                  <button
                    type="button"
                    className="pr-action-pill pr-action-pill--accent"
                    onClick={() => {
                      const pos =
                        system.resumePositions[`youtube:${activeSelectedItem.id}`]?.positionMs ?? 0;
                      onPlayContent('youtube', activeSelectedItem.id, undefined, pos);
                      setSelectedItem(null);
                    }}
                  >
                    {t(locale, 'youtube.resumeAction', {
                      time: formatResumeLabel(
                        system.resumePositions[`youtube:${activeSelectedItem.id}`].positionMs
                      ),
                    })}
                  </button>
                ) : null}
                <button
                  type="button"
                  className="pr-action-pill"
                  onClick={() => {
                    onPlayContent('youtube', activeSelectedItem.id, undefined, 0);
                    setSelectedItem(null);
                  }}
                >
                  {t(locale, 'player.fromStart')}
                </button>
              </div>
            ) : activeSelectedItem.seasons && activeSelectedItem.seasons.length > 0 ? (
              (() => {
                const nextUp = resolveNextUpForPhone(
                  activeSelectedItem,
                  system.resumePositions
                );
                const seasons = activeSelectedItem.seasons!;
                const currentSeason = seasons[selectedSeasonIdx] ?? seasons[0];
                return (
                  <>
                    {nextUp ? (
                      <button
                        type="button"
                        className="pr-action-pill pr-action-pill--accent pr-action-pill--full"
                        onClick={() => {
                          onPlayContent(
                            'vod',
                            activeSelectedItem.id,
                            nextUp.episodeId,
                            nextUp.resumePositionMs
                          );
                          setSelectedItem(null);
                        }}
                      >
                        {nextUp.mode === 'resume'
                          ? t(locale, 'sweettv.continueEpisode', {
                              s: nextUp.seasonNumber,
                              e: nextUp.episodeNumber,
                              time: formatResumeLabel(nextUp.resumePositionMs),
                            })
                          : t(locale, 'sweettv.nextUp', {
                              s: nextUp.seasonNumber,
                              e: nextUp.episodeNumber,
                            })}
                      </button>
                    ) : (
                      <div className="pr-empty-note">{t(locale, 'sweettv.comingSoon')}</div>
                    )}

                    <div className="pr-chip-grid pr-chip-grid--scroll">
                      {seasons.map((s, idx) => (
                        <button
                          key={s.number}
                          type="button"
                          className={`pr-chip pr-chip--sm ${
                            selectedSeasonIdx === idx ? 'pr-chip--accent' : ''
                          }`}
                          onClick={() => setSelectedSeasonIdx(idx)}
                        >
                          {s.title || t(locale, 'sweettv.seasonNumber', { n: s.number })}
                        </button>
                      ))}
                    </div>

                    <div className="pr-guide-list" data-testid="detail-episode-list">
                      {currentSeason.episodes.map((ep) => (
                        <button
                          key={ep.id}
                          type="button"
                          disabled={Boolean(ep.comingSoon)}
                          className={`pr-epg-hit ${ep.comingSoon ? 'pr-epg-hit--dim' : ''}`}
                          onClick={() => {
                            if (ep.comingSoon) return;
                            const rec =
                              system.resumePositions[`vod:${activeSelectedItem.id}:${ep.id}`];
                            onPlayContent(
                              'vod',
                              activeSelectedItem.id,
                              ep.id,
                              rec?.positionMs ?? 0
                            );
                            setSelectedItem(null);
                          }}
                        >
                          <div className="pr-epg-hit__time">E{ep.number}</div>
                          <div className="pr-epg-hit__body">
                            <div className="pr-epg-hit__title">{ep.title}</div>
                            <div className="pr-epg-hit__sub">
                              {ep.comingSoon
                                ? t(locale, 'sweettv.comingSoon')
                                : formatDurationMs(ep.durationMs)}
                            </div>
                          </div>
                        </button>
                      ))}
                    </div>
                  </>
                );
              })()
            ) : (
              <div className="pr-detail-actions">
                {(activeSelectedItem.kind === 'series' ||
                  activeSelectedItem.kind === 'show_tv' ||
                  activeSelectedItem.kind === 'show_vod') &&
                  activeSelectedItem.seasons === undefined && (
                    <div className="pr-empty-note" data-testid="detail-loading">
                      {t(locale, 'common.loading')}
                    </div>
                  )}
                <button
                  type="button"
                  className="pr-action-pill pr-action-pill--accent pr-action-pill--full"
                  onClick={() => {
                    const rec = system.resumePositions[`vod:${activeSelectedItem.id}`];
                    onPlayContent('vod', activeSelectedItem.id, undefined, rec?.positionMs ?? 0);
                    setSelectedItem(null);
                  }}
                >
                  {system.resumePositions[`vod:${activeSelectedItem.id}`]?.positionMs
                    ? t(locale, 'sweettv.continueFrom', {
                        time: formatResumeLabel(
                          system.resumePositions[`vod:${activeSelectedItem.id}`].positionMs
                        ),
                      })
                    : t(locale, 'common.watch')}
                </button>
              </div>
            )}

            <button
              type="button"
              className="pr-action-pill pr-action-pill--full pr-action-pill--close"
              onClick={() => setSelectedItem(null)}
            >
              {t(locale, 'common.close')}
            </button>
          </section>
        </div>
      )}
    </div>
  );
};
