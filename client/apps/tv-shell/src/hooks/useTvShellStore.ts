import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import {
  t,
  type AbrCap,
  type AudioOutput,
  type CastStateSnapshot,
  type CatalogMetaOption,
  type ChannelSummary,
  type ClientCommand,
  type CoreEvent,
  type EpgProgram,
  type LocaleCode,
  type NavigationKey,
  type OnboardingDoc,
  type PlayerSnapshot,
  type QuickResumeCapsule,
  type SystemStateSnapshot,
  type TvOsHostBridge,
  type TvOsHostEvent,
  type VodCatalogItem,
} from '@tvos/protocol';
import {
  appendDigitJump,
  closeTopModalFocus,
  computeGridScrollRow,
  createInitialFocusState,
  DIGIT_JUMP_COMMIT_MS,
  ensureValidGridFocus,
  getActiveModal,
  getSweetTvGridGeometry,
  HERO_PREVIEW_DWELL_MS,
  HOME_APP_ITEMS,
  HOME_IDLE_DIM_MS,
  NAV_SETTLE_DEBOUNCE_MS,
  openModalFocus,
  stepFocus,
  SWEETTV_SECTIONS,
  YOUTUBE_SECTIONS,
  type ActiveModalType,
  type FocusContext,
  type FocusState,
  type SweetTvSectionId,
  type YouTubeSectionId,
} from '../focus-engine.js';
import {
  buildGuideDayTabs,
  classifyGuideProgram,
  collapseComingSoonEpisodes,
  computeDayOffset,
  filterAndDeduplicateChannels,
  filterProgramsByDay,
  findDefaultGuideCursor,
  getDayBoundsMs,
  isMovieComingSoon,
  mergeEpgPrograms,
  resolveNextUpForShell,
  SWEETTV_CHANNEL_TABS,
  type GuideDayTab,
  type GuideDayTabItem,
  type GuideRow,
} from '../utils/channels.js';
import { useTimelineEngine, type TimelineEngineApi } from './useTimelineEngine.js';
import { KEYBOARD_ROWS, LANGUAGE_CATALOG, resolveLanguageOption } from '@tvos/ui-kit';

export interface ToastNotice {
  id: number;
  message: string;
  tone: 'error' | 'info';
}

export interface GuideReturnContext {
  channelId: string;
  dayOffset: number;
  programId: string;
  modalIndex: number;
}

export interface CatalogCacheEntry {
  items: VodCatalogItem[];
  total: number;
  genres: CatalogMetaOption[];
  sortModes: CatalogMetaOption[];
  categories: CatalogMetaOption[];
  loading: boolean;
  error: boolean;
  fetchedAtMs: number;
  stale?: boolean;
  revalidating?: boolean;
  requestId?: number;
}

interface CachedDetailEntry {
  item: VodCatalogItem;
  fetchedAtMs: number;
}

interface InFlightCatalogReq {
  cacheKey: string;
  offset: number;
  background: boolean;
}

const MAX_CATALOG_CACHE_ENTRIES = 64;
const MAX_DETAIL_CACHE_ENTRIES = 100;
const IDLE_PREFETCH_MS = 350;
const VOD_DETAIL_FRESH_MS = 15 * 60_000;
const VOD_DETAIL_SWR_MS = 2 * 60 * 60_000;
const LIVE_EPG_FRESH_MS = 3 * 60_000;
const ARCHIVE_EPG_FRESH_MS = 6 * 60 * 60_000;

function getCatalogFreshnessMs(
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
    // movies, series, shows
    return { freshMs: 10 * 60_000, swrMs: 60 * 60_000 };
  }
  if (section === 'search') {
    return { freshMs: 2 * 60_000, swrMs: 5 * 60_000 };
  }
  return { freshMs: 5 * 60_000, swrMs: 30 * 60_000 };
}

function buildCatalogCacheKey(params: {
  appId: 'sweettv' | 'youtube';
  section: string;
  folderId?: string;
  chipId: string;
  sortId: string;
  query: string;
  locale: LocaleCode;
  qualityCap: AbrCap;
}): string {
  const normChip =
    params.section !== 'channels' && (!params.chipId || params.chipId === '0')
      ? 'all'
      : params.chipId;
  return JSON.stringify([
    params.appId,
    params.section,
    params.folderId ?? '',
    normChip,
    params.sortId,
    params.query,
    params.locale,
    params.qualityCap,
  ]);
}

function buildDetailCacheKey(
  locale: LocaleCode,
  qualityCap: AbrCap,
  appId: 'sweettv' | 'youtube',
  itemId: string
): string {
  return JSON.stringify([locale, qualityCap, appId, itemId]);
}

function dayOffsetToLegacyGuideDay(offset: number): GuideDayTab {
  if (offset === -1) return 'yesterday';
  if (offset === 1) return 'tomorrow';
  return 'today';
}

const DEFAULT_SYSTEM_STATE: SystemStateSnapshot = {
  lang: 'ru',
  audioOut: 'hdmi',
  cecState: 'on',
  qualityCap: '1080p',
  favourites: [],
  resumePositions: {},
  ytKeysConfigured: true,
  ytSignedIn: true,
  ytProfiles: [],
  activeYtProfileId: null,
  ytHasChannel: 'yes',
  sweettvSignedIn: true,
  deviceIp: '192.168.2.2',
  networkKind: 'wifi',
};

const DEFAULT_CAST_STATE: CastStateSnapshot = {
  owner: 'shell',
  sinceMs: 0,
};

const DEFAULT_YT_CHIPS: Record<LocaleCode, readonly CatalogMetaOption[]> = {
  ru: [
    { id: 'all', label: 'Все' },
    { id: 'video', label: 'Видео' },
    { id: 'playlist', label: 'Плейлисты' },
    { id: 'channel', label: 'Каналы' },
    { id: 'live', label: 'Эфир' },
  ],
  uk: [
    { id: 'all', label: 'Усі' },
    { id: 'video', label: 'Відео' },
    { id: 'playlist', label: 'Плейлисти' },
    { id: 'channel', label: 'Канали' },
    { id: 'live', label: 'Ефір' },
  ],
  en: [
    { id: 'all', label: 'All' },
    { id: 'video', label: 'Video' },
    { id: 'playlist', label: 'Playlists' },
    { id: 'channel', label: 'Channels' },
    { id: 'live', label: 'Live' },
  ],
};

const DEFAULT_SWEETTV_GENRES: Record<LocaleCode, readonly CatalogMetaOption[]> = {
  ru: [
    { id: 'all', label: 'Все' },
    { id: 'drama', label: 'Драма' },
    { id: 'comedy', label: 'Комедия' },
    { id: 'scifi', label: 'Фантастика' },
    { id: 'action', label: 'Боевик' },
    { id: 'history', label: 'История' },
    { id: 'reality', label: 'Шоу' },
  ],
  uk: [
    { id: 'all', label: 'Усі' },
    { id: 'drama', label: 'Драма' },
    { id: 'comedy', label: 'Комедія' },
    { id: 'scifi', label: 'Фантастика' },
    { id: 'action', label: 'Екшн' },
    { id: 'history', label: 'Історія' },
    { id: 'reality', label: 'Шоу' },
  ],
  en: [
    { id: 'all', label: 'All' },
    { id: 'drama', label: 'Drama' },
    { id: 'comedy', label: 'Comedy' },
    { id: 'scifi', label: 'Sci-Fi' },
    { id: 'action', label: 'Action' },
    { id: 'history', label: 'History' },
    { id: 'reality', label: 'Shows' },
  ],
};

const ALL_CHIP_LABEL_BY_SECTION: Partial<
  Record<SweetTvSectionId, Record<LocaleCode, string>>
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

function normalizeSweetTvGenreChips(
  section: SweetTvSectionId,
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

const SORT_CYCLE = ['popular', 'imdb', 'newest', 'alpha'] as const;

const SEARCH_PRESETS = ['Дюна', 'Кайдаша', 'Холостяк', 'Карпати', 'МастерШеф'] as const;

export interface TvShellStore {
  locale: LocaleCode;
  selectedLanguageId: string;
  system: SystemStateSnapshot;
  cast: CastStateSnapshot;
  onboardingDocs: OnboardingDoc[];
  activeOnboardingDoc: OnboardingDoc | null;
  channels: ChannelSummary[];
  epgByChannel: Record<string, EpgProgram[]>;
  allPrograms: EpgProgram[];
  quickResume: QuickResumeCapsule[];
  focus: FocusState;
  activeModal: ActiveModalType | null;
  timeline: TimelineEngineApi;
  miniPlayerActive: boolean;
  toast: ToastNotice | null;
  clockNowMs: number;

  // SWEET.TV derived
  sweettvFilter: string;
  sweettvPendingFilter: string | null;
  sweettvSort: string;
  sweettvQuery: string;
  sweettvChips: readonly CatalogMetaOption[];
  sweettvItems: VodCatalogItem[];
  sweettvChannelsFiltered: ChannelSummary[];
  sweettvTotal: number;
  sweettvLoading: boolean;
  sweettvSettling: boolean;
  sweettvLivePreviewChannelId: string | null;

  // Modals data
  guideChannel: ChannelSummary | null;
  guideDay: GuideDayTab;
  guideDayOffset: number;
  guideDayTabs: GuideDayTabItem[];
  guideRows: GuideRow[];
  guideReturnContext: GuideReturnContext | null;
  epgLoading: boolean;
  detailItem: VodCatalogItem | null;
  detailSeasonIndex: number;
  vodDetailLoading: boolean;

  // YouTube derived
  youtubeFilter: string;
  youtubePendingFilter: string | null;
  youtubeQuery: string;
  youtubeNavStack: Array<{ key: string; title: string }>;
  youtubeChips: readonly CatalogMetaOption[];
  youtubeItems: VodCatalogItem[];
  youtubeTotal: number;
  youtubeLoading: boolean;
  youtubeSettling: boolean;
  youtubeError: boolean;
  youtubeStateCard: 'none' | 'need_key' | 'sign_in' | 'no_channel' | 'empty' | 'error';

  // Search modal
  searchInputTarget: 'sweettv' | 'youtube';
  searchDraft: string;

  // Actions
  dispatchKey: (key: NavigationKey | string) => void;
  openApp: (app: 'sweettv' | 'youtube') => void;
  setLocale: (lang: LocaleCode) => void;
}

export function useTvShellStore(
  bridge: TvOsHostBridge,
  initialLocale?: LocaleCode
): TvShellStore {
  const [system, setSystem] = useState<SystemStateSnapshot>(() => ({
    ...DEFAULT_SYSTEM_STATE,
    lang: initialLocale ?? DEFAULT_SYSTEM_STATE.lang,
  }));
  const [selectedLanguageId, setSelectedLanguageId] = useState<string>(
    () => resolveLanguageOption(initialLocale ?? DEFAULT_SYSTEM_STATE.lang).id
  );
  const [cast, setCast] = useState<CastStateSnapshot>(DEFAULT_CAST_STATE);
  const [onboardingDocs, setOnboardingDocs] = useState<OnboardingDoc[]>([]);
  const [channels, setChannels] = useState<ChannelSummary[]>([]);
  const [epgByChannel, setEpgByChannel] = useState<Record<string, EpgProgram[]>>({});
  const [quickResume, setQuickResume] = useState<QuickResumeCapsule[]>([]);
  const [focus, setFocus] = useState<FocusState>(() => createInitialFocusState());
  const [clockNowMs, setClockNowMs] = useState<number>(() => Date.now());
  const [toast, setToast] = useState<ToastNotice | null>(null);

  // SWEET.TV catalog & filters
  const [sweettvFilter, setSweettvFilter] = useState<string>('main');
  const [sweettvSort, setSweettvSort] = useState<string>('popular');
  const [sweettvQuery, setSweettvQuery] = useState<string>('');
  const [sweettvCatalog, setSweettvCatalog] = useState<CatalogCacheEntry>({
    items: [],
    total: 0,
    genres: [],
    sortModes: [],
    categories: [],
    loading: false,
    error: false,
    fetchedAtMs: 0,
  });
  const [sweettvLivePreviewChannelId, setSweettvLivePreviewChannelId] = useState<string | null>(
    null
  );
  const [sweettvSettling, setSweettvSettling] = useState<boolean>(false);
  const [youtubeSettling, setYoutubeSettling] = useState<boolean>(false);

  // Detail & Guide modal state
  const [guideChannelId, setGuideChannelId] = useState<string | null>(null);
  const [guideChannelFallback, setGuideChannelFallback] = useState<ChannelSummary | null>(null);
  const [guideDayOffset, setGuideDayOffset] = useState<number>(0);
  const [guideReturnContext, setGuideReturnContext] = useState<GuideReturnContext | null>(null);
  const [epgLoading, setEpgLoading] = useState<boolean>(false);
  const [detailItemId, setDetailItemId] = useState<string | null>(null);
  const [detailItemSnapshot, setDetailItemSnapshot] = useState<VodCatalogItem | null>(null);
  const [detailSeasonIndex, setDetailSeasonIndex] = useState<number>(0);
  const [vodDetailLoading, setVodDetailLoading] = useState<boolean>(false);

  // YouTube catalog & filters
  const [youtubeFilter, setYoutubeFilter] = useState<string>('all');
  const [youtubeQuery, setYoutubeQuery] = useState<string>('');
  const [youtubeNavStack, setYoutubeNavStack] = useState<Array<{ key: string; title: string }>>(
    []
  );
  const [youtubeCatalog, setYoutubeCatalog] = useState<CatalogCacheEntry>({
    items: [],
    total: 0,
    genres: [],
    sortModes: [],
    categories: [],
    loading: false,
    error: false,
    fetchedAtMs: 0,
  });

  // Search modal
  const [searchInputTarget, setSearchInputTarget] = useState<'sweettv' | 'youtube'>('sweettv');
  const [searchDraft, setSearchDraft] = useState<string>('');

  const locale = system.lang;

  const allPrograms = useMemo(() => {
    const out: EpgProgram[] = [];
    for (const list of Object.values(epgByChannel)) {
      for (const prog of list) {
        out.push(prog);
      }
    }
    return out;
  }, [epgByChannel]);

  const timeline = useTimelineEngine(
    bridge,
    allPrograms,
    focus.screen === 'player'
  );

  const miniPlayerActive =
    timeline.effectiveSnapshot.mode !== 'idle' && focus.screen !== 'player';

  const activeOnboardingDoc = useMemo(
    () => onboardingDocs.find((d) => d.state === 'active') ?? null,
    [onboardingDocs]
  );

  const toastSeqRef = useRef(1);
  const showToast = useCallback((message: string, tone: 'error' | 'info' = 'info') => {
    const id = toastSeqRef.current++;
    setToast({ id, message, tone });
  }, []);

  useEffect(() => {
    if (!toast) return undefined;
    const timer = setTimeout(() => {
      setToast((cur) => (cur?.id === toast.id ? null : cur));
    }, 3500);
    return () => clearTimeout(timer);
  }, [toast]);

  // Surface timeline errors via localized toast
  useEffect(() => {
    if (!timeline.lastError) return;
    const codeKey = `errors.${timeline.lastError.code}` as const;
    const translated = t(locale, codeKey);
    const msg =
      translated && translated !== codeKey
        ? translated
        : t(locale, 'errors.commandFailed', { reason: timeline.lastError.message });
    showToast(msg, 'error');
  }, [timeline.lastError, locale, showToast]);

  // 1-second clock tick for Home clock & Guide relative time
  useEffect(() => {
    const timer = setInterval(() => {
      setClockNowMs(Date.now());
    }, 30_000);
    return () => clearInterval(timer);
  }, []);

  // Derived SWEET.TV channel list (with 9-tab filter, SD-twin dedup, 4K filter)
  const sweettvChannelsFiltered = useMemo(() => {
    if (focus.sweettvSection === 'channels') {
      return filterAndDeduplicateChannels(
        channels,
        system.qualityCap,
        sweettvFilter,
        sweettvQuery
      );
    }
    if (focus.sweettvSection === 'favourites') {
      const favSet = new Set(system.favourites);
      return filterAndDeduplicateChannels(
        channels.filter((ch) => ch.favourite || favSet.has(`ch:${ch.id}`)),
        system.qualityCap,
        'all',
        sweettvQuery
      );
    }
    if (focus.sweettvSection === 'search') {
      return filterAndDeduplicateChannels(
        channels,
        system.qualityCap,
        'all',
        sweettvQuery
      );
    }
    return [];
  }, [channels, system.qualityCap, system.favourites, focus.sweettvSection, sweettvFilter, sweettvQuery]);

  // Build unified card items for SWEET.TV 4x2 grid
  const sweettvItems = useMemo<VodCatalogItem[]>(() => {
    if (focus.sweettvSection === 'channels') {
      return sweettvChannelsFiltered.map((ch) => ({
        id: ch.id,
        kind: 'show_tv' as const,
        title: ch.title,
        subtitle: `${ch.number}`,
        posterUri: ch.logoUri,
        favourite: ch.favourite,
      }));
    }
    if (focus.sweettvSection === 'favourites') {
      const chItems: VodCatalogItem[] = sweettvChannelsFiltered.map((ch) => ({
        id: ch.id,
        kind: 'show_tv' as const,
        title: ch.title,
        subtitle: `${ch.number}`,
        posterUri: ch.logoUri,
        favourite: true,
      }));
      const seen = new Set(chItems.map((i) => i.id));
      const vodFavs = sweettvCatalog.items.filter((i) => !seen.has(i.id));
      return [...chItems, ...vodFavs];
    }
    return sweettvCatalog.items;
  }, [focus.sweettvSection, sweettvChannelsFiltered, sweettvCatalog.items]);

  const sweettvChips = useMemo<readonly CatalogMetaOption[]>(() => {
    if (focus.sweettvSection === 'channels') {
      return SWEETTV_CHANNEL_TABS[locale];
    }
    if (
      focus.sweettvSection === 'movies' ||
      focus.sweettvSection === 'series' ||
      focus.sweettvSection === 'shows'
    ) {
      const base =
        sweettvCatalog.genres.length > 0
          ? sweettvCatalog.genres
          : DEFAULT_SWEETTV_GENRES[locale];
      return normalizeSweetTvGenreChips(focus.sweettvSection, locale, base);
    }
    return [];
  }, [focus.sweettvSection, locale, sweettvCatalog.genres]);

  const youtubeChips = useMemo<readonly CatalogMetaOption[]>(() => {
    return youtubeCatalog.genres.length > 0
      ? youtubeCatalog.genres
      : DEFAULT_YT_CHIPS[locale];
  }, [locale, youtubeCatalog.genres]);

  const youtubeStateCard = useMemo<
    'none' | 'need_key' | 'sign_in' | 'no_channel' | 'empty' | 'error'
  >(() => {
    if (!system.ytKeysConfigured) return 'need_key';
    if (!system.ytSignedIn) return 'sign_in';
    if (system.ytHasChannel === 'no') return 'no_channel';
    if (youtubeCatalog.error) return 'error';
    if (!youtubeSettling && !youtubeCatalog.loading && youtubeCatalog.items.length === 0) return 'empty';
    return 'none';
  }, [
    system.ytKeysConfigured,
    system.ytSignedIn,
    system.ytHasChannel,
    youtubeCatalog.error,
    youtubeCatalog.loading,
    youtubeCatalog.items.length,
    youtubeSettling,
  ]);

  const activeModal = getActiveModal(focus);

  // Client-side tab data cache & hydrated VOD detail cache
  const catalogCacheRef = useRef<Map<string, CatalogCacheEntry>>(new Map());
  const requestSeqRef = useRef<number>(1);
  const nextRequestId = useCallback(() => {
    const id = requestSeqRef.current;
    requestSeqRef.current += 1;
    return id;
  }, []);
  const activeSweetTvReqIdRef = useRef<number>(0);
  const activeYouTubeReqIdRef = useRef<number>(0);
  const activeEpgReqIdRef = useRef<number>(0);
  const activeDetailTxIdRef = useRef<number>(0);
  const inFlightCatalogReqByIdRef = useRef<Map<number, InFlightCatalogReq>>(new Map());
  const detailByIdRef = useRef<Map<string, CachedDetailEntry>>(new Map());
  const detailUserTouchedSeasonRef = useRef<boolean>(false);
  const detailItemSnapshotRef = useRef<VodCatalogItem | null>(null);
  detailItemSnapshotRef.current = detailItemSnapshot;
  const guideChannelIdRef = useRef<string | null>(null);
  guideChannelIdRef.current = guideChannelId;
  const attemptedPaginationOffsetsRef = useRef<Set<string>>(new Set());
  const requestedEpgDaysRef = useRef<Map<string, number>>(new Map());
  const pendingGuideTargetRef = useRef<{
    channelId: string;
    dayOffset: number;
    programId?: string;
    startMs?: number;
    fallbackIndex?: number;
  } | null>(null);

  const systemRef = useRef(system);
  systemRef.current = system;
  const clockNowMsRef = useRef(clockNowMs);
  clockNowMsRef.current = clockNowMs;
  const epgByChannelRef = useRef(epgByChannel);
  epgByChannelRef.current = epgByChannel;
  const guideReturnContextRef = useRef(guideReturnContext);
  guideReturnContextRef.current = guideReturnContext;
  const detailItemIdRef = useRef(detailItemId);
  detailItemIdRef.current = detailItemId;
  const searchInputTargetRef = useRef(searchInputTarget);
  searchInputTargetRef.current = searchInputTarget;
  const lastPlayerModeRef = useRef<PlayerSnapshot['mode']>('idle');
  const sweettvCatalogRef = useRef(sweettvCatalog);
  sweettvCatalogRef.current = sweettvCatalog;
  const youtubeCatalogRef = useRef(youtubeCatalog);
  youtubeCatalogRef.current = youtubeCatalog;

  const setCachedCatalogEntry = useCallback((key: string, entry: CatalogCacheEntry) => {
    const cache = catalogCacheRef.current;
    if (cache.has(key)) {
      cache.delete(key);
    } else {
      while (cache.size >= MAX_CATALOG_CACHE_ENTRIES) {
        const oldestKey = cache.keys().next().value;
        if (oldestKey === undefined) break;
        cache.delete(oldestKey);
      }
    }
    cache.set(key, entry);
  }, []);

  const getCachedCatalogEntry = useCallback((key: string): CatalogCacheEntry | undefined => {
    const cache = catalogCacheRef.current;
    const found = cache.get(key);
    if (!found) return undefined;
    cache.delete(key);
    cache.set(key, found);
    return found;
  }, []);

  const setCachedDetailEntry = useCallback((key: string, entry: CachedDetailEntry) => {
    const cache = detailByIdRef.current;
    if (cache.has(key)) {
      cache.delete(key);
    } else {
      while (cache.size >= MAX_DETAIL_CACHE_ENTRIES) {
        const oldestKey = cache.keys().next().value;
        if (oldestKey === undefined) break;
        cache.delete(oldestKey);
      }
    }
    cache.set(key, entry);
  }, []);

  const getCachedDetailEntry = useCallback((key: string): CachedDetailEntry | undefined => {
    const cache = detailByIdRef.current;
    const found = cache.get(key);
    if (!found) return undefined;
    cache.delete(key);
    cache.set(key, found);
    return found;
  }, []);

  // Request catalog helper (with SWR tab data cache & monotonic requestId)
  const requestSweetTvCatalog = useCallback(
    (
      section: SweetTvSectionId,
      filter: string,
      sort: string,
      query: string,
      offset = 0,
      options?: {
        force?: boolean;
        background?: boolean;
        localeOverride?: LocaleCode;
        qualityCapOverride?: AbrCap;
      }
    ) => {
      if (section === 'channels') return;
      const effLocale = options?.localeOverride ?? systemRef.current.lang;
      const effCap = options?.qualityCapOverride ?? systemRef.current.qualityCap;
      const cacheKey = buildCatalogCacheKey({
        appId: 'sweettv',
        section,
        chipId: filter,
        sortId: sort,
        query,
        locale: effLocale,
        qualityCap: effCap,
      });

      const now = Date.now();
      const { freshMs, swrMs } = getCatalogFreshnessMs('sweettv', section);
      let servedStale = false;

      if (offset === 0 && !options?.force) {
        const cached = getCachedCatalogEntry(cacheKey);
        if (cached && !cached.loading && !cached.error) {
          const age = Math.max(0, now - cached.fetchedAtMs);
          if (freshMs > 0 && age < freshMs) {
            if (!options?.background) {
              setSweettvCatalog(cached);
            }
            return;
          }
          if (swrMs > 0 && age < swrMs) {
            servedStale = true;
            if (!options?.background) {
              setSweettvCatalog({ ...cached, loading: false, revalidating: true });
            }
          }
        }
      }

      if (offset === 0 && options?.force) {
        const prefix = `${cacheKey}@`;
        for (const pKey of Array.from(attemptedPaginationOffsetsRef.current)) {
          if (pKey.startsWith(prefix)) {
            attemptedPaginationOffsetsRef.current.delete(pKey);
          }
        }
      }

      const requestId = nextRequestId();
      const isBackground = Boolean(options?.background) || servedStale;
      if (!isBackground) {
        activeSweetTvReqIdRef.current = requestId;
        setSweettvCatalog((prev) => ({
          ...prev,
          items: offset === 0 ? [] : prev.items,
          loading: true,
          error: false,
        }));
      }
      inFlightCatalogReqByIdRef.current.set(requestId, {
        cacheKey,
        offset,
        background: isBackground,
      });
      bridge.sendCommand({
        type: 'LOAD_CATALOG',
        requestId,
        source: 'sweettv',
        section,
        filter,
        sort,
        query: query || undefined,
        offset,
        limit: 16,
      });
    },
    [bridge, getCachedCatalogEntry, nextRequestId]
  );

  const requestYouTubeCatalog = useCallback(
    (
      section: YouTubeSectionId,
      folderId: string | undefined,
      filter: string,
      query: string,
      offset = 0,
      options?: {
        force?: boolean;
        background?: boolean;
        localeOverride?: LocaleCode;
        qualityCapOverride?: AbrCap;
      }
    ) => {
      const effLocale = options?.localeOverride ?? systemRef.current.lang;
      const effCap = options?.qualityCapOverride ?? systemRef.current.qualityCap;
      const cacheKey = buildCatalogCacheKey({
        appId: 'youtube',
        section,
        folderId,
        chipId: filter,
        sortId: '',
        query,
        locale: effLocale,
        qualityCap: effCap,
      });

      const now = Date.now();
      const { freshMs, swrMs } = getCatalogFreshnessMs('youtube', section);
      let servedStale = false;

      if (offset === 0 && !options?.force) {
        const cached = getCachedCatalogEntry(cacheKey);
        if (cached && !cached.loading && !cached.error) {
          const age = Math.max(0, now - cached.fetchedAtMs);
          if (freshMs > 0 && age < freshMs) {
            if (!options?.background) {
              setYoutubeCatalog(cached);
            }
            return;
          }
          if (swrMs > 0 && age < swrMs) {
            servedStale = true;
            if (!options?.background) {
              setYoutubeCatalog({ ...cached, loading: false, revalidating: true });
            }
          }
        }
      }

      if (offset === 0 && options?.force) {
        const prefix = `${cacheKey}@`;
        for (const pKey of Array.from(attemptedPaginationOffsetsRef.current)) {
          if (pKey.startsWith(prefix)) {
            attemptedPaginationOffsetsRef.current.delete(pKey);
          }
        }
      }

      const requestId = nextRequestId();
      const isBackground = Boolean(options?.background) || servedStale;
      if (!isBackground) {
        activeYouTubeReqIdRef.current = requestId;
        setYoutubeCatalog((prev) => ({
          ...prev,
          items: offset === 0 ? [] : prev.items,
          loading: true,
          error: false,
        }));
      }
      inFlightCatalogReqByIdRef.current.set(requestId, {
        cacheKey,
        offset,
        background: isBackground,
      });
      bridge.sendCommand({
        type: 'LOAD_CATALOG',
        requestId,
        source: 'youtube',
        section,
        folderId,
        searchKind:
          filter === 'video' ||
          filter === 'channel' ||
          filter === 'playlist' ||
          filter === 'live'
            ? filter
            : undefined,
        filter,
        query: query || undefined,
        offset,
        limit: 16,
      });
    },
    [bridge, getCachedCatalogEntry, nextRequestId]
  );

  // Refs for latest state inside timers/callbacks
  const focusRef = useRef(focus);
  focusRef.current = focus;
  const miniPlayerActiveRef = useRef(miniPlayerActive);
  miniPlayerActiveRef.current = miniPlayerActive;
  const channelsRef = useRef(channels);
  channelsRef.current = channels;
  const sweettvItemsRef = useRef(sweettvItems);
  sweettvItemsRef.current = sweettvItems;
  const sweettvFilterRef = useRef(sweettvFilter);
  sweettvFilterRef.current = sweettvFilter;
  const sweettvSortRef = useRef(sweettvSort);
  sweettvSortRef.current = sweettvSort;
  const sweettvQueryRef = useRef(sweettvQuery);
  sweettvQueryRef.current = sweettvQuery;
  const youtubeFilterRef = useRef(youtubeFilter);
  youtubeFilterRef.current = youtubeFilter;
  const youtubeQueryRef = useRef(youtubeQuery);
  youtubeQueryRef.current = youtubeQuery;
  const youtubeNavStackRef = useRef(youtubeNavStack);
  youtubeNavStackRef.current = youtubeNavStack;

  // Chip & rail debounce timer refs
  const chipTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const clearChipTimer = useCallback(() => {
    if (chipTimerRef.current !== null) {
      clearTimeout(chipTimerRef.current);
      chipTimerRef.current = null;
    }
  }, []);

  const railTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const pendingRailActionRef = useRef<(() => void) | null>(null);
  const clearRailTimer = useCallback(() => {
    if (railTimerRef.current !== null) {
      clearTimeout(railTimerRef.current);
      railTimerRef.current = null;
    }
    pendingRailActionRef.current = null;
  }, []);

  const flushRailTimer = useCallback(() => {
    if (railTimerRef.current !== null) {
      clearTimeout(railTimerRef.current);
      railTimerRef.current = null;
    }
    const action = pendingRailActionRef.current;
    pendingRailActionRef.current = null;
    action?.();
  }, []);

  const applySweetTvChip = useCallback(
    (section: SweetTvSectionId, chipId: string) => {
      setSweettvSettling(false);
      setSweettvFilter(chipId);
      setFocus((prev) =>
        prev.gridScrollRow !== 0 || (prev.zone === 'sweettv_grid' && prev.index !== 0)
          ? {
              ...prev,
              gridScrollRow: 0,
              index: prev.zone === 'sweettv_grid' ? 0 : prev.index,
            }
          : prev
      );
      if (section !== 'channels') {
        requestSweetTvCatalog(
          section,
          chipId,
          sweettvSortRef.current,
          sweettvQueryRef.current,
          0
        );
      }
    },
    [requestSweetTvCatalog]
  );

  const applyYouTubeChip = useCallback(
    (section: YouTubeSectionId, chipId: string) => {
      setYoutubeSettling(false);
      setYoutubeFilter(chipId);
      setFocus((prev) =>
        prev.gridScrollRow !== 0 || (prev.zone === 'youtube_grid' && prev.index !== 0)
          ? {
              ...prev,
              gridScrollRow: 0,
              index: prev.zone === 'youtube_grid' ? 0 : prev.index,
            }
          : prev
      );
      const folderId = youtubeNavStackRef.current[youtubeNavStackRef.current.length - 1]?.key;
      requestYouTubeCatalog(section, folderId, chipId, youtubeQueryRef.current, 0);
    },
    [requestYouTubeCatalog]
  );

  const scheduleSweetTvChip = useCallback(
    (section: SweetTvSectionId, chipId: string) => {
      clearChipTimer();
      setSweettvSettling(true);
      chipTimerRef.current = setTimeout(() => {
        chipTimerRef.current = null;
        setFocus((prev) => {
          const next = {
            ...prev,
            pendingChipId: null,
            pendingChipTarget: null,
          };
          focusRef.current = next;
          return next;
        });
        applySweetTvChip(section, chipId);
      }, NAV_SETTLE_DEBOUNCE_MS);
    },
    [applySweetTvChip, clearChipTimer]
  );

  const scheduleYouTubeChip = useCallback(
    (section: YouTubeSectionId, chipId: string) => {
      clearChipTimer();
      setYoutubeSettling(true);
      chipTimerRef.current = setTimeout(() => {
        chipTimerRef.current = null;
        setFocus((prev) => {
          const next = {
            ...prev,
            pendingChipId: null,
            pendingChipTarget: null,
          };
          focusRef.current = next;
          return next;
        });
        applyYouTubeChip(section, chipId);
      }, NAV_SETTLE_DEBOUNCE_MS);
    },
    [applyYouTubeChip, clearChipTimer]
  );

  const scheduleSweetTvRailLoad = useCallback(
    (nextSec: SweetTvSectionId, defaultFilter: string) => {
      clearRailTimer();
      // Settle-to-Render Skeleton Navigation:
      // Immediately enter skeleton state (zero intermediate card renders, image decodes, or LOAD_CATALOG)
      // and commit the single settled target after NAV_SETTLE_DEBOUNCE_MS (280ms) or explicit OK/RIGHT.
      setSweettvSettling(true);
      const fire = () => {
        setSweettvSettling(false);
        setSweettvFilter(defaultFilter);
        if (nextSec !== 'channels') {
          requestSweetTvCatalog(
            nextSec,
            defaultFilter,
            sweettvSortRef.current,
            sweettvQueryRef.current,
            0
          );
        }
      };
      pendingRailActionRef.current = fire;
      railTimerRef.current = setTimeout(() => {
        railTimerRef.current = null;
        const action = pendingRailActionRef.current;
        pendingRailActionRef.current = null;
        action?.();
      }, NAV_SETTLE_DEBOUNCE_MS);
    },
    [clearRailTimer, requestSweetTvCatalog]
  );

  const scheduleYouTubeRailLoad = useCallback(
    (nextSec: YouTubeSectionId) => {
      clearRailTimer();
      setYoutubeSettling(true);
      const fire = () => {
        setYoutubeSettling(false);
        setYoutubeNavStack([]);
        setYoutubeFilter('all');
        requestYouTubeCatalog(nextSec, undefined, 'all', youtubeQueryRef.current, 0);
      };
      pendingRailActionRef.current = fire;
      railTimerRef.current = setTimeout(() => {
        railTimerRef.current = null;
        const action = pendingRailActionRef.current;
        pendingRailActionRef.current = null;
        action?.();
      }, NAV_SETTLE_DEBOUNCE_MS);
    },
    [clearRailTimer, requestYouTubeCatalog]
  );

  // Live Hero Hover Preview timer (1.0s dwell, strictly when miniPlayerActive === false)
  const previewTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const stopLiveHeroPreview = useCallback(() => {
    if (previewTimerRef.current !== null) {
      clearTimeout(previewTimerRef.current);
      previewTimerRef.current = null;
    }
    setSweettvLivePreviewChannelId(null);
  }, []);

  useEffect(() => {
    stopLiveHeroPreview();
    if (
      focus.screen !== 'sweettv' ||
      focus.zone !== 'sweettv_grid' ||
      focus.sweettvSection !== 'channels' ||
      activeModal !== null ||
      miniPlayerActive ||
      focus.digitJumpBuffer.length > 0
    ) {
      return undefined;
    }
    const item = sweettvItems[focus.index];
    if (!item) return undefined;
    previewTimerRef.current = setTimeout(() => {
      previewTimerRef.current = null;
      if (!miniPlayerActiveRef.current) {
        setSweettvLivePreviewChannelId(item.id);
      }
    }, HERO_PREVIEW_DWELL_MS);
    return () => {
      if (previewTimerRef.current !== null) {
        clearTimeout(previewTimerRef.current);
        previewTimerRef.current = null;
      }
    };
  }, [
    focus.screen,
    focus.zone,
    focus.index,
    focus.sweettvSection,
    focus.digitJumpBuffer,
    activeModal,
    miniPlayerActive,
    sweettvItems,
    stopLiveHeroPreview,
  ]);

  // 0-9 Numeric channel jump timer (1.5s commit)
  const digitTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const commitDigitJump = useCallback(
    (digits: string) => {
      if (!digits) return;
      const num = Number.parseInt(digits, 10);
      setFocus((prev) => ({ ...prev, digitJumpBuffer: '' }));
      if (!Number.isFinite(num)) return;
      const matched = channelsRef.current.find((c) => c.number === num);
      if (!matched) {
        showToast(t(system.lang, 'sweettv.noChannelNumber', { n: num }), 'info');
        return;
      }
      stopLiveHeroPreview();
      setGuideReturnContext(null);
      guideReturnContextRef.current = null;
      lastPlayerModeRef.current = 'live';
      timeline.sendOptimisticCommand((txId) => ({
        type: 'PLAY_CHANNEL',
        txId,
        channelId: matched.id,
      }));
      setFocus((prev) => ({
        ...prev,
        previousScreen: prev.screen === 'player' ? prev.previousScreen : prev.screen,
        screen: 'player',
        zone: 'player_transport',
        index: 2,
        modalStack: [],
      }));
    },
    [showToast, stopLiveHeroPreview, system.lang, timeline]
  );

  const pushDigit = useCallback(
    (digit: string) => {
      if (!/^[0-9]$/.test(digit)) return;
      stopLiveHeroPreview();
      if (digitTimerRef.current !== null) {
        clearTimeout(digitTimerRef.current);
      }
      let nextBuffer = digit;
      setFocus((prev) => {
        const updated = appendDigitJump(prev, digit);
        nextBuffer = updated.digitJumpBuffer;
        return updated;
      });
      digitTimerRef.current = setTimeout(() => {
        digitTimerRef.current = null;
        commitDigitJump(nextBuffer);
      }, DIGIT_JUMP_COMMIT_MS);
    },
    [commitDigitJump, stopLiveHeroPreview]
  );

  // 30s Idle dim timer on Home screen
  const idleTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const resetIdleTimer = useCallback(() => {
    if (idleTimerRef.current !== null) {
      clearTimeout(idleTimerRef.current);
      idleTimerRef.current = null;
    }
    if (focusRef.current.screen === 'home' && !getActiveModal(focusRef.current)) {
      idleTimerRef.current = setTimeout(() => {
        setFocus((prev) =>
          prev.screen === 'home' && prev.modalStack.length === 0
            ? { ...prev, idleDimmed: true }
            : prev
        );
      }, HOME_IDLE_DIM_MS);
    }
  }, []);

  useEffect(() => {
    resetIdleTimer();
    return () => {
      if (idleTimerRef.current !== null) {
        clearTimeout(idleTimerRef.current);
        idleTimerRef.current = null;
      }
    };
  }, [focus.screen, activeModal, resetIdleTimer]);

  // Save Quick Resume helper when leaving an app
  const saveQuickResumeFor = useCallback(
    (appId: 'sweettv' | 'youtube') => {
      const snap = timeline.effectiveSnapshot;
      if (appId === 'sweettv') {
        const curItem = sweettvItemsRef.current[focusRef.current.index];
        bridge.sendCommand({
          type: 'SAVE_QUICK_RESUME',
          capsule: {
            appId: 'sweettv',
            section: focusRef.current.sweettvSection,
            filter: sweettvFilterRef.current,
            focusKey: curItem ? `${curItem.kind}:${curItem.id}` : 'ch:0',
            scrollIndex: focusRef.current.gridScrollRow,
            navStack: [
              {
                key: focusRef.current.sweettvSection,
                title: focusRef.current.sweettvSection,
              },
            ],
            mediaRef: snap.channelId
              ? { kind: snap.mode === 'archive' ? 'archive' : 'channel', id: snap.channelId, positionMs: snap.positionMs }
              : snap.contentId
                ? { kind: 'vod', id: snap.contentId, positionMs: snap.positionMs }
                : null,
            updatedAtMs: Date.now(),
          },
        });
      } else {
        bridge.sendCommand({
          type: 'SAVE_QUICK_RESUME',
          capsule: {
            appId: 'youtube',
            section: focusRef.current.youtubeSection,
            filter: youtubeFilterRef.current,
            focusKey: `yt:${focusRef.current.index}`,
            scrollIndex: focusRef.current.gridScrollRow,
            navStack: youtubeNavStackRef.current.length > 0
              ? youtubeNavStackRef.current
              : [{ key: focusRef.current.youtubeSection, title: focusRef.current.youtubeSection }],
            mediaRef:
              snap.sourceApp === 'youtube' && snap.contentId
                ? { kind: 'youtube', id: snap.contentId, positionMs: snap.positionMs }
                : null,
            updatedAtMs: Date.now(),
          },
        });
      }
    },
    [bridge, timeline.effectiveSnapshot]
  );

  // Open SWEET.TV or YouTube (optionally from QuickResumeCapsule)
  const openApp = useCallback(
    (app: 'sweettv' | 'youtube', capsule?: QuickResumeCapsule) => {
      stopLiveHeroPreview();
      if (app === 'sweettv') {
        const targetSection = (
          capsule && SWEETTV_SECTIONS.includes(capsule.section as SweetTvSectionId)
            ? capsule.section
            : focusRef.current.sweettvSection
        ) as SweetTvSectionId;
        const targetFilter =
          capsule?.filter || (targetSection === 'channels' ? 'main' : 'all');
        const railIdx = SWEETTV_SECTIONS.indexOf(targetSection);

        setSweettvFilter(targetFilter);
        if (targetSection !== 'channels') {
          requestSweetTvCatalog(
            targetSection,
            targetFilter,
            sweettvSortRef.current,
            sweettvQueryRef.current,
            0
          );
        }
        setFocus((prev) => ({
          ...prev,
          screen: 'sweettv',
          previousScreen: 'sweettv',
          sweettvSection: targetSection,
          sweettvRailIndex: railIdx >= 0 ? railIdx : 6,
          zone: 'sweettv_grid',
          index: 0,
          gridScrollRow: capsule?.scrollIndex ?? 0,
          modalStack: [],
          idleDimmed: false,
        }));
      } else {
        const targetSection = (
          capsule && YOUTUBE_SECTIONS.includes(capsule.section as YouTubeSectionId)
            ? capsule.section
            : focusRef.current.youtubeSection
        ) as YouTubeSectionId;
        const targetFilter = capsule?.filter || 'all';
        const railIdx = YOUTUBE_SECTIONS.indexOf(targetSection);

        const restoredStack = capsule?.navStack?.slice(1) ?? [];
        const restoredFolderId = restoredStack[restoredStack.length - 1]?.key;
        setYoutubeFilter(targetFilter);
        setYoutubeNavStack(restoredStack);
        requestYouTubeCatalog(
          targetSection,
          restoredFolderId,
          targetFilter,
          youtubeQueryRef.current,
          0
        );
        setFocus((prev) => ({
          ...prev,
          screen: 'youtube',
          previousScreen: 'youtube',
          youtubeSection: targetSection,
          youtubeRailIndex: railIdx >= 0 ? railIdx : 0,
          zone: 'youtube_grid',
          index: 0,
          gridScrollRow: capsule?.scrollIndex ?? 0,
          modalStack: [],
          idleDimmed: false,
        }));
      }
    },
    [requestSweetTvCatalog, requestYouTubeCatalog, stopLiveHeroPreview]
  );

  // Derived Guide & Detail data
  const guideChannel = useMemo(
    () =>
      channels.find((c) => c.id === guideChannelId) ??
      (guideChannelFallback?.id === guideChannelId ? guideChannelFallback : null),
    [channels, guideChannelFallback, guideChannelId]
  );

  const guideDayTabs = useMemo<GuideDayTabItem[]>(
    () => buildGuideDayTabs(guideChannel ?? undefined, locale, clockNowMs),
    [guideChannel, locale, clockNowMs]
  );

  const guideDay: GuideDayTab = dayOffsetToLegacyGuideDay(guideDayOffset);

  const guideRows = useMemo<GuideRow[]>(() => {
    if (!guideChannelId) return [];
    const raw = epgByChannel[guideChannelId] ?? [];
    const dayPrograms = filterProgramsByDay(raw, guideDayOffset, clockNowMs);
    return dayPrograms.map((p) =>
      classifyGuideProgram(p, guideChannel ?? undefined, clockNowMs)
    );
  }, [guideChannelId, epgByChannel, guideDayOffset, clockNowMs, guideChannel]);

  // Snap focused row when async EPG_SLICE arrives for a pending guide target
  useEffect(() => {
    const pending = pendingGuideTargetRef.current;
    if (
      !pending ||
      activeModal !== 'guide' ||
      guideChannelId !== pending.channelId ||
      guideDayOffset !== pending.dayOffset ||
      guideRows.length === 0
    ) {
      return;
    }
    let idx = -1;
    if (pending.programId) {
      idx = guideRows.findIndex((r) => r.program.id === pending.programId);
    }
    if (idx < 0 && pending.startMs !== undefined) {
      const targetStart = pending.startMs;
      idx = guideRows.findIndex(
        (r) =>
          r.program.startMs === targetStart ||
          (r.program.startMs <= targetStart && targetStart < r.program.endMs)
      );
    }
    if (idx < 0 && pending.fallbackIndex !== undefined) {
      idx = Math.max(0, Math.min(pending.fallbackIndex, guideRows.length - 1));
    }
    pendingGuideTargetRef.current = null;
    if (idx >= 0) {
      setFocus((p) =>
        getActiveModal(p) === 'guide' && p.modalZone === 'list' && p.modalIndex !== idx
          ? { ...p, modalIndex: idx }
          : p
      );
    }
  }, [activeModal, guideChannelId, guideDayOffset, guideRows]);

  const detailItem = useMemo(() => {
    if (!detailItemId) return null;
    const gridItem =
      sweettvItems.find((i) => i.id === detailItemId) ??
      youtubeCatalog.items.find((i) => i.id === detailItemId) ??
      null;
    if (detailItemSnapshot && detailItemSnapshot.id === detailItemId) {
      return gridItem ? { ...gridItem, ...detailItemSnapshot } : detailItemSnapshot;
    }
    return gridItem;
  }, [detailItemId, sweettvItems, youtubeCatalog.items, detailItemSnapshot]);

  // Pagination append near end of grid (Section 9.3: deduplicate by id, preserve index & scrollRow)
  useEffect(() => {
    const { cols } = getSweetTvGridGeometry(focus.sweettvSection, miniPlayerActive);
    if (
      focus.screen === 'sweettv' &&
      focus.zone === 'sweettv_grid' &&
      focus.sweettvSection !== 'channels' &&
      sweettvCatalog.items.length > 0 &&
      sweettvCatalog.items.length < sweettvCatalog.total &&
      focus.index >= Math.max(0, sweettvCatalog.items.length - cols) &&
      !sweettvCatalog.loading
    ) {
      const cacheKey = buildCatalogCacheKey({
        appId: 'sweettv',
        section: focus.sweettvSection,
        chipId: sweettvFilter,
        sortId: sweettvSort,
        query: sweettvQuery,
        locale: system.lang,
        qualityCap: system.qualityCap,
      });
      const pageKey = `${cacheKey}@${sweettvCatalog.items.length}`;
      if (!attemptedPaginationOffsetsRef.current.has(pageKey)) {
        attemptedPaginationOffsetsRef.current.add(pageKey);
        requestSweetTvCatalog(
          focus.sweettvSection,
          sweettvFilter,
          sweettvSort,
          sweettvQuery,
          sweettvCatalog.items.length
        );
      }
    }
  }, [
    focus.screen,
    focus.zone,
    focus.index,
    focus.sweettvSection,
    miniPlayerActive,
    sweettvCatalog.items.length,
    sweettvCatalog.total,
    sweettvCatalog.loading,
    sweettvFilter,
    sweettvSort,
    sweettvQuery,
    system.lang,
    system.qualityCap,
    requestSweetTvCatalog,
  ]);

  useEffect(() => {
    const cols = miniPlayerActive ? 3 : 4;
    if (
      focus.screen === 'youtube' &&
      focus.zone === 'youtube_grid' &&
      youtubeCatalog.items.length > 0 &&
      youtubeCatalog.items.length < youtubeCatalog.total &&
      focus.index >= Math.max(0, youtubeCatalog.items.length - cols) &&
      !youtubeCatalog.loading
    ) {
      const folderId = youtubeNavStack[youtubeNavStack.length - 1]?.key;
      const cacheKey = buildCatalogCacheKey({
        appId: 'youtube',
        section: focus.youtubeSection,
        folderId,
        chipId: youtubeFilter,
        sortId: '',
        query: youtubeQuery,
        locale: system.lang,
        qualityCap: system.qualityCap,
      });
      const pageKey = `${cacheKey}@${youtubeCatalog.items.length}`;
      if (!attemptedPaginationOffsetsRef.current.has(pageKey)) {
        attemptedPaginationOffsetsRef.current.add(pageKey);
        requestYouTubeCatalog(
          focus.youtubeSection,
          folderId,
          youtubeFilter,
          youtubeQuery,
          youtubeCatalog.items.length
        );
      }
    }
  }, [
    focus.screen,
    focus.zone,
    focus.index,
    focus.youtubeSection,
    miniPlayerActive,
    youtubeCatalog.items.length,
    youtubeCatalog.total,
    youtubeCatalog.loading,
    youtubeNavStack,
    youtubeFilter,
    youtubeQuery,
    system.lang,
    system.qualityCap,
    requestYouTubeCatalog,
  ]);

  // Ensure focus never stays trapped on empty grid (once loading/settling finishes) or off-screen after grid geometry change
  useEffect(() => {
    if (focus.screen === 'sweettv') {
      const { cols, visibleRows } = getSweetTvGridGeometry(
        focus.sweettvSection,
        miniPlayerActive
      );
      if (
        focus.zone === 'sweettv_grid' &&
        !sweettvSettling &&
        (focus.sweettvSection === 'channels' || !sweettvCatalog.loading)
      ) {
        const adjusted = ensureValidGridFocus(
          focus,
          sweettvItems.length,
          'sweettv',
          cols,
          visibleRows
        );
        if (adjusted !== focus) {
          setFocus(adjusted);
        }
      } else if (focus.zone === 'sweettv_empty' && !sweettvSettling && sweettvItems.length > 0) {
        setFocus((prev) => ({
          ...prev,
          zone: 'sweettv_grid',
          index: 0,
          gridScrollRow: 0,
        }));
      } else if (
        !sweettvSettling &&
        (focus.sweettvSection === 'channels' || !sweettvCatalog.loading)
      ) {
        const maxScrollRow = Math.max(
          0,
          Math.ceil(sweettvItems.length / Math.max(1, cols)) - visibleRows
        );
        if (focus.gridScrollRow > maxScrollRow) {
          setFocus((prev) => ({ ...prev, gridScrollRow: maxScrollRow }));
        }
      }
    } else if (focus.screen === 'youtube') {
      const cols = miniPlayerActive ? 3 : 4;
      if (focus.zone === 'youtube_grid' && !youtubeSettling && !youtubeCatalog.loading) {
        const adjusted = ensureValidGridFocus(
          focus,
          youtubeCatalog.items.length,
          'youtube',
          cols,
          2
        );
        if (adjusted !== focus) {
          setFocus(adjusted);
        }
      } else if (focus.zone === 'youtube_empty' && !youtubeSettling && youtubeStateCard === 'none') {
        setFocus((prev) => ({
          ...prev,
          zone: 'youtube_grid',
          index: 0,
          gridScrollRow: 0,
        }));
      } else if (!youtubeSettling && !youtubeCatalog.loading) {
        const maxScrollRow = Math.max(
          0,
          Math.ceil(youtubeCatalog.items.length / Math.max(1, cols)) - 2
        );
        if (focus.gridScrollRow > maxScrollRow) {
          setFocus((prev) => ({ ...prev, gridScrollRow: maxScrollRow }));
        }
      }
    }
  }, [
    focus,
    miniPlayerActive,
    sweettvCatalog.loading,
    sweettvItems.length,
    sweettvSettling,
    youtubeCatalog.items.length,
    youtubeCatalog.loading,
    youtubeSettling,
    youtubeStateCard,
  ]);

  // Idle predictive image prefetch (>= 350ms D-pad idle)
  useEffect(() => {
    if (!bridge.prefetchImage) return undefined;
    if (activeModal !== null) return undefined;
    if (
      (focus.screen !== 'sweettv' || focus.zone !== 'sweettv_grid') &&
      (focus.screen !== 'youtube' || focus.zone !== 'youtube_grid')
    ) {
      return undefined;
    }

    const timer = setTimeout(() => {
      if (focus.screen === 'sweettv') {
        const { cols, visibleRows } = getSweetTvGridGeometry(
          focus.sweettvSection,
          miniPlayerActive
        );
        const nextRowStart = (focus.gridScrollRow + visibleRows) * cols;
        const nextSlice = sweettvItems.slice(nextRowStart, nextRowStart + cols);
        for (const item of nextSlice) {
          if (item.posterUri) bridge.prefetchImage?.(item.posterUri);
        }
      } else if (focus.screen === 'youtube') {
        const cols = miniPlayerActive ? 3 : 4;
        const nextRowStart = (focus.gridScrollRow + 2) * cols;
        const nextSlice = youtubeCatalog.items.slice(nextRowStart, nextRowStart + cols);
        for (const item of nextSlice) {
          if (item.posterUri) bridge.prefetchImage?.(item.posterUri);
        }
      }
    }, IDLE_PREFETCH_MS);

    return () => clearTimeout(timer);
  }, [
    bridge,
    activeModal,
    focus.screen,
    focus.zone,
    focus.index,
    focus.gridScrollRow,
    focus.sweettvSection,
    miniPlayerActive,
    sweettvItems,
    youtubeCatalog.items,
  ]);

  const ensureGuideDaySubscribed = useCallback(
    (channelId: string, dayOffset: number, coverInitialWindow: boolean) => {
      const now = clockNowMsRef.current;
      const wallNow = Date.now();
      const dayBounds = getDayBoundsMs(dayOffset, now);
      const ttlMs = dayOffset === 0 ? LIVE_EPG_FRESH_MS : ARCHIVE_EPG_FRESH_MS;
      const targetKey = `${channelId}:${dayBounds.startMs}`;
      const existingRows = filterProgramsByDay(
        epgByChannelRef.current[channelId] ?? [],
        dayOffset,
        now
      );

      if (coverInitialWindow) {
        const lastFetched = requestedEpgDaysRef.current.get(targetKey);
        if (
          lastFetched !== undefined &&
          wallNow - lastFetched < ttlMs &&
          existingRows.length > 0
        ) {
          setEpgLoading(false);
          return;
        }
        const fromMs = Math.min(now - 2 * 86_400_000, dayBounds.startMs);
        const toMs = Math.max(now + 2 * 86_400_000, dayBounds.endMs);
        for (let d = -2; d <= 2; d += 1) {
          const b = getDayBoundsMs(d, now);
          requestedEpgDaysRef.current.set(`${channelId}:${b.startMs}`, wallNow);
        }
        requestedEpgDaysRef.current.set(targetKey, wallNow);
        const requestId = nextRequestId();
        activeEpgReqIdRef.current = requestId;
        if (existingRows.length === 0) {
          setEpgLoading(true);
        }
        bridge.sendCommand({
          type: 'SUBSCRIBE_EPG',
          requestId,
          channelIds: [channelId],
          fromMs,
          toMs,
        });
        return;
      }
      const lastFetched = requestedEpgDaysRef.current.get(targetKey);
      if (lastFetched === undefined || wallNow - lastFetched >= ttlMs) {
        requestedEpgDaysRef.current.set(targetKey, wallNow);
        const requestId = nextRequestId();
        activeEpgReqIdRef.current = requestId;
        if (existingRows.length === 0) {
          setEpgLoading(true);
        }
        bridge.sendCommand({
          type: 'SUBSCRIBE_EPG',
          requestId,
          channelIds: [channelId],
          fromMs: dayBounds.startMs,
          toMs: dayBounds.endMs,
        });
      }
    },
    [bridge, nextRequestId]
  );

  const restoreGuideFromContext = useCallback(
    (ctx: GuideReturnContext, baseState: FocusState): FocusState => {
      const ch = channelsRef.current.find((c) => c.id === ctx.channelId) ?? null;
      const now = clockNowMsRef.current;
      const raw = epgByChannelRef.current[ctx.channelId] ?? [];
      const rows = filterProgramsByDay(raw, ctx.dayOffset, now).map((p) =>
        classifyGuideProgram(p, ch ?? undefined, now)
      );
      const matchedIdx = rows.findIndex((r) => r.program.id === ctx.programId);
      const targetIdx =
        matchedIdx >= 0
          ? matchedIdx
          : Math.max(0, Math.min(ctx.modalIndex, Math.max(0, rows.length - 1)));
      setGuideChannelId(ctx.channelId);
      setGuideDayOffset(ctx.dayOffset);
      setGuideReturnContext(null);
      guideReturnContextRef.current = null;
      if (rows.length === 0) {
        pendingGuideTargetRef.current = {
          channelId: ctx.channelId,
          dayOffset: ctx.dayOffset,
          programId: ctx.programId,
          fallbackIndex: ctx.modalIndex,
        };
        ensureGuideDaySubscribed(ctx.channelId, ctx.dayOffset, false);
      } else {
        pendingGuideTargetRef.current = null;
      }
      return openModalFocus(baseState, 'guide', 'list', targetIdx);
    },
    [ensureGuideDaySubscribed]
  );

  // Open Channel Guide helper
  const openChannelGuide = useCallback(
    (
      channel: ChannelSummary,
      options?: {
        dayOffset?: number;
        programId?: string;
        startMs?: number;
        isFallbackChannel?: boolean;
      }
    ) => {
      stopLiveHeroPreview();
      const now = clockNowMsRef.current;
      const archiveDays = Math.max(
        0,
        Math.min(7, Math.floor((channel.archiveHours ?? 0) / 24))
      );
      const rawOffset = options?.dayOffset ?? 0;
      const targetOffset = Math.max(-archiveDays, Math.min(3, rawOffset));
      setGuideChannelId(channel.id);
      setGuideChannelFallback(options?.isFallbackChannel ? channel : null);
      setGuideDayOffset(targetOffset);

      const raw = epgByChannelRef.current[channel.id] ?? [];
      const rows = filterProgramsByDay(raw, targetOffset, now).map((p) =>
        classifyGuideProgram(p, channel, now)
      );

      if (rows.length === 0 || options?.dayOffset === undefined) {
        ensureGuideDaySubscribed(channel.id, targetOffset, true);
      } else {
        ensureGuideDaySubscribed(channel.id, targetOffset, false);
      }

      let cursor = -1;
      if (options?.programId) {
        cursor = rows.findIndex((r) => r.program.id === options.programId);
      }
      if (cursor < 0 && options?.startMs !== undefined) {
        const targetStart = options.startMs;
        cursor = rows.findIndex(
          (r) =>
            r.program.startMs === targetStart ||
            (r.program.startMs <= targetStart && targetStart < r.program.endMs)
        );
      }
      if (cursor >= 0) {
        pendingGuideTargetRef.current = null;
      } else {
        if (options?.programId || options?.startMs !== undefined) {
          pendingGuideTargetRef.current = {
            channelId: channel.id,
            dayOffset: targetOffset,
            programId: options.programId,
            startMs: options.startMs,
          };
        } else {
          pendingGuideTargetRef.current = null;
        }
        cursor = findDefaultGuideCursor(rows);
      }
      setFocus((p) => openModalFocus(p, 'guide', 'list', cursor));
    },
    [ensureGuideDaySubscribed, stopLiveHeroPreview]
  );

  // Handle OK action across screens & modals
  const handleOkAction = useCallback(
    (curFocus: FocusState) => {
      // Cast / Web-app blocking overlay
      if (cast.owner !== 'shell') {
        bridge.sendCommand({
          type: 'CAST_CONTROL',
          txId: timeline.allocateTxId(),
          action: 'return_shell',
        });
        return;
      }

      // Onboarding blocking overlay
      if (activeOnboardingDoc) {
        if (curFocus.modalIndex === 0) {
          bridge.sendCommand({
            type: 'ONBOARDING_ACTION',
            txId: timeline.allocateTxId(),
            service: activeOnboardingDoc.service,
            flow: activeOnboardingDoc.flow,
            action: 'step_next',
          });
        } else if (curFocus.modalIndex === 1) {
          bridge.sendCommand({
            type: 'ONBOARDING_ACTION',
            txId: timeline.allocateTxId(),
            service: activeOnboardingDoc.service,
            flow: activeOnboardingDoc.flow,
            action: 'renew',
          });
        } else {
          bridge.sendCommand({
            type: 'ONBOARDING_ACTION',
            txId: timeline.allocateTxId(),
            service: activeOnboardingDoc.service,
            flow: activeOnboardingDoc.flow,
            action: 'cancel',
          });
        }
        return;
      }

      const modal = getActiveModal(curFocus);
      if (modal) {
        if (modal === 'guide') {
          if (curFocus.modalZone === 'tabs') {
            const tab = guideDayTabs[curFocus.modalIndex];
            if (tab) {
              setGuideDayOffset(tab.offset);
              if (guideChannel) {
                ensureGuideDaySubscribed(guideChannel.id, tab.offset, false);
              }
            }
            return;
          }
          if (curFocus.modalZone === 'actions') {
            if (curFocus.modalIndex === 0 && guideChannel) {
              bridge.sendCommand({
                type: 'TOGGLE_FAVOURITE',
                txId: timeline.allocateTxId(),
                favKey: `ch:${guideChannel.id}`,
              });
            } else {
              setGuideReturnContext(null);
              guideReturnContextRef.current = null;
              pendingGuideTargetRef.current = null;
              setFocus((p) => closeTopModalFocus(p));
            }
            return;
          }
          // modalZone === 'list'
          const row = guideRows[curFocus.modalIndex];
          if (!row) return;
          if (row.status === 'expired') {
            showToast(t(locale, 'sweettv.noArchive'), 'info');
            return;
          }
          if (row.status === 'future') {
            showToast(t(locale, 'common.soon'), 'info');
            return;
          }
          if (!guideChannel) return;
          const nextReturnCtx: GuideReturnContext = {
            channelId: guideChannel.id,
            dayOffset: guideDayOffset,
            programId: row.program.id,
            modalIndex: curFocus.modalIndex,
          };
          setGuideReturnContext(nextReturnCtx);
          guideReturnContextRef.current = nextReturnCtx;
          lastPlayerModeRef.current = row.status === 'archive' ? 'archive' : 'live';
          timeline.sendOptimisticCommand((txId) => ({
            type: 'PLAY_CHANNEL',
            txId,
            channelId: guideChannel.id,
            startTimestampMs:
              row.status === 'archive' ? row.program.startMs : undefined,
          }));
          setFocus((p) => ({
            ...closeTopModalFocus(p),
            previousScreen: 'sweettv',
            screen: 'player',
            zone: 'player_transport',
            index: 2,
          }));
          return;
        }

        if (modal === 'movie_detail' && detailItem) {
          if (curFocus.modalIndex === 0 || curFocus.modalIndex === 1) {
            if (isMovieComingSoon(detailItem)) {
              showToast(t(locale, 'sweettv.comingSoon'), 'info');
              return;
            }
            setGuideReturnContext(null);
            guideReturnContextRef.current = null;
            lastPlayerModeRef.current = 'vod';
            const startOffsetMs = curFocus.modalIndex === 1 ? 0 : undefined;
            timeline.sendOptimisticCommand((txId) => ({
              type: 'PLAY_CONTENT',
              txId,
              source: 'vod',
              contentId: detailItem.id,
              startOffsetMs,
            }));
            setFocus((p) => ({
              ...closeTopModalFocus(p),
              previousScreen: 'sweettv',
              screen: 'player',
              zone: 'player_transport',
              index: 2,
            }));
          } else if (curFocus.modalIndex === 2) {
            bridge.sendCommand({
              type: 'TOGGLE_FAVOURITE',
              txId: timeline.allocateTxId(),
              favKey: `vod:${detailItem.id}`,
            });
          } else {
            setFocus((p) => closeTopModalFocus(p));
          }
          return;
        }

        if (modal === 'series_detail' && detailItem) {
          const seasons = detailItem.seasons ?? [];
          if (curFocus.modalZone === 'tabs') {
            detailUserTouchedSeasonRef.current = true;
            setDetailSeasonIndex(
              Math.max(0, Math.min(curFocus.modalIndex, Math.max(0, seasons.length - 1)))
            );
            return;
          }
          if (curFocus.modalZone === 'actions') {
            if (curFocus.modalIndex === 0 || curFocus.modalIndex === 1) {
              const nextUp = resolveNextUpForShell(detailItem, system.resumePositions);
              if (!nextUp || nextUp.episode.comingSoon) {
                showToast(t(locale, 'sweettv.comingSoon'), 'info');
                return;
              }
              setGuideReturnContext(null);
              guideReturnContextRef.current = null;
              lastPlayerModeRef.current = 'vod';
              const startOffsetMs =
                curFocus.modalIndex === 1 ? 0 : nextUp.resumePositionMs || undefined;
              timeline.sendOptimisticCommand((txId) => ({
                type: 'PLAY_CONTENT',
                txId,
                source: 'vod',
                contentId: detailItem.id,
                episodeId: nextUp.episode.id,
                startOffsetMs,
              }));
              setFocus((p) => ({
                ...closeTopModalFocus(p),
                previousScreen: 'sweettv',
                screen: 'player',
                zone: 'player_transport',
                index: 2,
              }));
            } else {
              const prefix =
                detailItem.kind === 'show_tv' || detailItem.kind === 'show_vod'
                  ? 'show:'
                  : 'vod:';
              bridge.sendCommand({
                type: 'TOGGLE_FAVOURITE',
                txId: timeline.allocateTxId(),
                favKey: `${prefix}${detailItem.id}`,
              });
            }
            return;
          }
          // modalZone === 'list' (episode row resolved directly from collapsed row's episode id)
          const activeSeason = seasons[detailSeasonIndex] ?? seasons[0];
          const episodes = activeSeason?.episodes ?? [];
          const collapsed = collapseComingSoonEpisodes(
            episodes,
            t(locale, 'common.soon')
          );
          const selectedRow = collapsed[curFocus.modalIndex];
          if (
            !selectedRow ||
            selectedRow.comingSoon ||
            selectedRow.type === 'coming_soon_group' ||
            !selectedRow.episode ||
            selectedRow.episode.comingSoon
          ) {
            showToast(t(locale, 'sweettv.comingSoon'), 'info');
            return;
          }
          const targetEpisodeId = selectedRow.episode.id;
          const resolvedEp = episodes.find((e) => e.id === targetEpisodeId);
          if (!resolvedEp || resolvedEp.comingSoon) {
            showToast(t(locale, 'sweettv.comingSoon'), 'info');
            return;
          }
          setGuideReturnContext(null);
          guideReturnContextRef.current = null;
          lastPlayerModeRef.current = 'vod';
          timeline.sendOptimisticCommand((txId) => ({
            type: 'PLAY_CONTENT',
            txId,
            source: 'vod',
            contentId: detailItem.id,
            episodeId: resolvedEp.id,
          }));
          setFocus((p) => ({
            ...closeTopModalFocus(p),
            previousScreen: 'sweettv',
            screen: 'player',
            zone: 'player_transport',
            index: 2,
          }));
          return;
        }

        if (modal === 'settings') {
          if (curFocus.langPickerOpen) {
            const option =
              LANGUAGE_CATALOG[curFocus.langPickerIndex] ?? LANGUAGE_CATALOG[0];
            setSelectedLanguageId(option.id);
            bridge.sendCommand({
              type: 'SET_SYSTEM_PREF',
              txId: timeline.allocateTxId(),
              lang: option.coreLocale,
            });
            setFocus((p) => ({
              ...p,
              langPickerOpen: false,
              modalIndex: 0,
            }));
            return;
          }

          const idx = curFocus.modalIndex;
          if (idx === 0) {
            const currentIdx = Math.max(
              0,
              LANGUAGE_CATALOG.findIndex((opt) => opt.id === selectedLanguageId)
            );
            setFocus((p) => ({
              ...p,
              langPickerOpen: true,
              langPickerIndex: currentIdx,
            }));
          } else if (idx === 1 || idx === 2) {
            const audioOut: AudioOutput = idx === 1 ? 'hdmi' : 'headphones';
            bridge.sendCommand({
              type: 'SET_SYSTEM_PREF',
              txId: timeline.allocateTxId(),
              audioOut,
            });
          } else if (idx >= 3 && idx <= 5) {
            const caps: AbrCap[] = ['720p', '1080p', 'unlimited'];
            bridge.sendCommand({
              type: 'SET_SYSTEM_PREF',
              txId: timeline.allocateTxId(),
              qualityCap: caps[idx - 3],
            });
          } else if (idx === 6) {
            bridge.sendCommand({
              type: 'ONBOARDING_ACTION',
              txId: timeline.allocateTxId(),
              service: 'sweettv',
              flow: 'signin',
              action: system.sweettvSignedIn ? 'sign_out' : 'start',
            });
            if (!system.sweettvSignedIn) {
              setFocus((p) => closeTopModalFocus(p));
            }
          } else if (idx === 7) {
            bridge.sendCommand({
              type: 'ONBOARDING_ACTION',
              txId: timeline.allocateTxId(),
              service: 'youtube',
              flow: 'signin',
              action: system.ytSignedIn ? 'sign_out' : 'start',
            });
            if (!system.ytSignedIn) {
              setFocus((p) => closeTopModalFocus(p));
            }
          } else if (idx === 8) {
            bridge.sendCommand({
              type: 'ONBOARDING_ACTION',
              txId: timeline.allocateTxId(),
              service: 'youtube',
              flow: 'keys',
              action: 'start',
            });
            setFocus((p) => closeTopModalFocus(p));
          } else if (idx === 9) {
            bridge.sendCommand({
              type: 'CEC_CONTROL',
              txId: timeline.allocateTxId(),
              action: 'wake',
            });
          } else if (idx === 10) {
            bridge.sendCommand({
              type: 'CEC_CONTROL',
              txId: timeline.allocateTxId(),
              action: 'standby',
            });
          } else if (idx === 11) {
            // Phone & Network QR category — informational pane, BACK closes Settings
            return;
          } else {
            setFocus((p) => closeTopModalFocus(p));
          }
          return;
        }

        if (modal === 'cec') {
          if (curFocus.modalIndex === 0) {
            bridge.sendCommand({
              type: 'CEC_CONTROL',
              txId: timeline.allocateTxId(),
              action: 'standby',
            });
          } else if (curFocus.modalIndex === 1) {
            bridge.sendCommand({
              type: 'CEC_CONTROL',
              txId: timeline.allocateTxId(),
              action: 'wake',
            });
          } else if (curFocus.modalIndex === 2) {
            bridge.sendCommand({
              type: 'CEC_CONTROL',
              txId: timeline.allocateTxId(),
              action: 'wake',
            });
            showToast(t(locale, 'cec.restart'), 'info');
          } else {
            setFocus((p) => closeTopModalFocus(p));
          }
          return;
        }

        if (modal === 'accounts') {
          if (curFocus.modalIndex === 0) {
            bridge.sendCommand({
              type: 'ONBOARDING_ACTION',
              txId: timeline.allocateTxId(),
              service: 'sweettv',
              flow: 'signin',
              action: system.sweettvSignedIn ? 'sign_out' : 'start',
            });
            if (!system.sweettvSignedIn) {
              setFocus((p) => closeTopModalFocus(p));
            }
          } else if (curFocus.modalIndex === 1) {
            bridge.sendCommand({
              type: 'ONBOARDING_ACTION',
              txId: timeline.allocateTxId(),
              service: 'youtube',
              flow: 'signin',
              action: system.ytSignedIn ? 'sign_out' : 'start',
            });
            if (!system.ytSignedIn) {
              setFocus((p) => closeTopModalFocus(p));
            }
          } else if (curFocus.modalIndex === 2) {
            bridge.sendCommand({
              type: 'ONBOARDING_ACTION',
              txId: timeline.allocateTxId(),
              service: 'youtube',
              flow: 'keys',
              action: 'start',
            });
            setFocus((p) => closeTopModalFocus(p));
          } else {
            setFocus((p) => closeTopModalFocus(p));
          }
          return;
        }

        if (modal === 'webapps') {
          const apps = ['netflix', 'disney', 'prime', 'max'] as const;
          if (curFocus.modalIndex < apps.length) {
            bridge.sendCommand({
              type: 'CAST_CONTROL',
              txId: timeline.allocateTxId(),
              action: 'launch_webapp',
              appName: apps[curFocus.modalIndex],
            });
            setFocus((p) => closeTopModalFocus(p));
          } else {
            setFocus((p) => closeTopModalFocus(p));
          }
          return;
        }

        if (modal === 'search_input') {
          let nextQ: string | null = null;
          if (curFocus.modalIndex < SEARCH_PRESETS.length) {
            nextQ = SEARCH_PRESETS[curFocus.modalIndex];
          } else if (curFocus.modalIndex >= 5 && curFocus.modalIndex < 34) {
            const m = curFocus.modalIndex;
            const rows = KEYBOARD_ROWS[locale === 'en' ? 'qwerty' : 'cyrillic'];
            const token = m < 15 ? rows[0]?.[m - 5] : m < 25 ? rows[1]?.[m - 15] : rows[2]?.[m - 25];
            if (token === 'GO') nextQ = searchDraft;
            else if (token === 'DEL') { setSearchDraft((p) => p.slice(0, -1)); return; }
            else if (token === 'SPACE') { setSearchDraft((p) => `${p} `); return; }
            else if (token) { setSearchDraft((p) => `${p}${token}`); return; }
          }
          if (nextQ !== null) {
            setSearchDraft(nextQ);
            if (searchInputTarget === 'sweettv') {
              setSweettvQuery(nextQ);
              if (curFocus.sweettvSection !== 'channels') {
                requestSweetTvCatalog(
                  curFocus.sweettvSection,
                  sweettvFilterRef.current,
                  sweettvSortRef.current,
                  nextQ,
                  0
                );
              }
            } else {
              setYoutubeQuery(nextQ);
              requestYouTubeCatalog(
                curFocus.youtubeSection,
                youtubeNavStackRef.current[youtubeNavStackRef.current.length - 1]?.key,
                youtubeFilterRef.current,
                nextQ,
                0
              );
            }
            setFocus((p) => closeTopModalFocus(p));
          } else {
            setFocus((p) => closeTopModalFocus(p));
          }
          return;
        }

        // phone_network / player_info
        setFocus((p) => closeTopModalFocus(p));
        return;
      }

      // Mini-player OK
      if (curFocus.zone === 'mini_player') {
        if (curFocus.index === 0) {
          setFocus((p) => ({
            ...p,
            previousScreen: p.screen === 'player' ? p.previousScreen : p.screen,
            screen: 'player',
            zone: 'player_transport',
            index: 2,
          }));
        } else {
          timeline.sendOptimisticCommand((txId) => ({
            type: 'STOP_PLAYBACK',
            txId,
          }));
          setFocus((p) => ({
            ...p,
            zone:
              p.screen === 'sweettv'
                ? 'sweettv_grid'
                : p.screen === 'youtube'
                  ? 'youtube_grid'
                  : 'home_apps',
            index: 0,
            gridScrollRow: 0,
          }));
        }
        return;
      }

      // Player OSD OK
      if (curFocus.screen === 'player') {
        const snap = timeline.effectiveSnapshot;
        const resolved = timeline.resolved;
        if (curFocus.zone === 'player_scrubber') {
          timeline.sendOptimisticCommand((txId) => ({
            type: 'SET_PAUSED',
            txId,
            paused: !snap.paused,
          }));
          return;
        }
        if (curFocus.zone === 'player_transport') {
          const isVod = snap.mode === 'vod';
          const deltaBack = isVod ? -10_000 : -15_000;
          const deltaFwd = isVod ? 30_000 : 60_000;
          if (curFocus.index === 0) {
            bridge.sendCommand({
              type: 'STEP_PROGRAM',
              txId: timeline.allocateTxId(),
              direction: 'prev',
            });
          } else if (curFocus.index === 1) {
            timeline.sendOptimisticCommand((txId) => ({
              type: 'SEEK_TO',
              txId,
              targetMs: resolved.positionMs + deltaBack,
            }));
          } else if (curFocus.index === 2) {
            timeline.sendOptimisticCommand((txId) => ({
              type: 'SET_PAUSED',
              txId,
              paused: !snap.paused,
            }));
          } else if (curFocus.index === 3) {
            timeline.sendOptimisticCommand((txId) => ({
              type: 'SEEK_TO',
              txId,
              targetMs: resolved.positionMs + deltaFwd,
            }));
          } else if (curFocus.index === 4) {
            bridge.sendCommand({
              type: 'STEP_PROGRAM',
              txId: timeline.allocateTxId(),
              direction: 'next',
            });
          } else if (curFocus.index === 5) {
            const target = isVod
              ? 0
              : resolved.currentProgram?.startMs ?? snap.window.minSeekMs;
            timeline.sendOptimisticCommand((txId) => ({
              type: 'SEEK_TO',
              txId,
              targetMs: target,
            }));
          } else if (curFocus.index === 6) {
            timeline.sendOptimisticCommand((txId) => ({
              type: 'SEEK_TO',
              txId,
              targetMs: resolved.liveEdgeMs,
            }));
          }
          return;
        }
        if (curFocus.zone === 'player_speed') {
          const speeds = [1, 1.25, 1.5, 2] as const;
          if (curFocus.index < 4) {
            timeline.sendOptimisticCommand((txId) => ({
              type: 'SET_SPEED',
              txId,
              speed: speeds[curFocus.index],
            }));
          } else if (curFocus.index === 4) {
            setFocus((p) => openModalFocus(p, 'player_info', 'actions', 0));
          } else if (curFocus.index === 6) {
            const activeChannel = snap.channelId
              ? channels.find((c) => c.id === snap.channelId)
              : undefined;
            if (
              activeChannel &&
              (resolved.effectiveMode === 'live' ||
                resolved.effectiveMode === 'archive')
            ) {
              const targetMs =
                resolved.currentProgram?.startMs ?? resolved.positionMs;
              const dayOffset = computeDayOffset(targetMs, clockNowMsRef.current);
              openChannelGuide(activeChannel, {
                dayOffset,
                programId: resolved.currentProgram?.id,
                startMs: resolved.currentProgram?.startMs ?? targetMs,
              });
            }
          } else {
            // Minimize to 480x270 PiP mini-player (or restore Guide modal if entered from Guide)
            const baseState: FocusState = {
              ...curFocus,
              screen: curFocus.previousScreen,
              zone:
                curFocus.previousScreen === 'sweettv'
                  ? 'sweettv_grid'
                  : curFocus.previousScreen === 'youtube'
                    ? 'youtube_grid'
                    : 'home_apps',
              index: 0,
            };
            if (guideReturnContextRef.current) {
              setFocus(
                restoreGuideFromContext(guideReturnContextRef.current, baseState)
              );
            } else {
              setFocus(baseState);
            }
          }
          return;
        }
      }

      // Home screen OK
      if (curFocus.screen === 'home') {
        if (curFocus.zone === 'home_drawer') {
          if (curFocus.index === 0) {
            setSearchInputTarget('sweettv');
            setSearchDraft(sweettvQuery);
            openApp('sweettv');
            setFocus((p) => ({
              ...openModalFocus(
                { ...p, sweettvSection: 'search', sweettvRailIndex: 0 },
                'search_input',
                'list',
                0
              ),
            }));
          } else if (curFocus.index === 1) {
            setFocus((p) => openModalFocus(p, 'accounts', 'list', 0));
          } else if (curFocus.index === 2) {
            setFocus((p) => openModalFocus(p, 'phone_network', 'actions', 0));
          } else if (curFocus.index === 3) {
            setFocus((p) => openModalFocus(p, 'settings', 'list', 0));
          } else if (curFocus.index === 4) {
            setFocus((p) => openModalFocus(p, 'cec', 'list', 0));
          }
          return;
        }
        if (curFocus.zone === 'home_resume') {
          const cap = quickResume[curFocus.index];
          if (cap) {
            openApp(cap.appId, cap);
          }
          return;
        }
        if (curFocus.zone === 'home_apps') {
          const appKey = HOME_APP_ITEMS[curFocus.index];
          if (appKey === 'app_sweettv') {
            openApp('sweettv');
          } else if (appKey === 'app_youtube') {
            openApp('youtube');
          } else if (appKey === 'app_cast') {
            setFocus((p) => openModalFocus(p, 'phone_network', 'actions', 0));
          } else if (appKey === 'app_settings') {
            setFocus((p) => openModalFocus(p, 'settings', 'list', 0));
          }
          return;
        }
      }

      // SWEET.TV screen OK
      if (curFocus.screen === 'sweettv') {
        if (curFocus.zone === 'sweettv_rail') {
          clearRailTimer();
          setSweettvSettling(false);
          const sec = SWEETTV_SECTIONS[curFocus.index] ?? 'channels';
          stopLiveHeroPreview();
          const defaultFilter = sec === 'channels' ? 'main' : 'all';
          setSweettvFilter(defaultFilter);
          if (sec !== 'channels') {
            requestSweetTvCatalog(sec, defaultFilter, sweettvSort, sweettvQuery, 0);
          }
          setFocus((p) => ({
            ...p,
            sweettvSection: sec,
            sweettvRailIndex: curFocus.index,
            zone: sec === 'search' ? 'sweettv_header' : 'sweettv_grid',
            index: 0,
            gridScrollRow: 0,
          }));
          return;
        }
        if (curFocus.zone === 'sweettv_header') {
          if (curFocus.index === 0) {
            stopLiveHeroPreview();
            setSearchInputTarget('sweettv');
            setSearchDraft(sweettvQuery);
            setFocus((p) => openModalFocus(p, 'search_input', 'list', 0));
          } else if (curFocus.index === 1) {
            const curIdx = SORT_CYCLE.indexOf(
              sweettvSort as (typeof SORT_CYCLE)[number]
            );
            const nextSort = SORT_CYCLE[(curIdx + 1) % SORT_CYCLE.length];
            setSweettvSort(nextSort);
            setFocus((p) => (p.gridScrollRow !== 0 ? { ...p, gridScrollRow: 0 } : p));
            if (curFocus.sweettvSection !== 'channels') {
              requestSweetTvCatalog(
                curFocus.sweettvSection,
                sweettvFilter,
                nextSort,
                sweettvQuery,
                0
              );
            }
          } else if (curFocus.index === 2) {
            const targetItem = sweettvItems[0];
            if (targetItem) {
              const prefix =
                curFocus.sweettvSection === 'channels'
                  ? 'ch:'
                  : targetItem.kind === 'show_tv' || targetItem.kind === 'show_vod'
                    ? 'show:'
                    : 'vod:';
              bridge.sendCommand({
                type: 'TOGGLE_FAVOURITE',
                txId: timeline.allocateTxId(),
                favKey: `${prefix}${targetItem.id}`,
              });
            }
          } else if (curFocus.index === 3) {
            const targetCh =
              channels.find((c) => c.id === sweettvItems[0]?.id) ?? channels[0];
            if (targetCh) {
              openChannelGuide(targetCh);
            }
          }
          return;
        }
        if (curFocus.zone === 'sweettv_chips') {
          const chip = sweettvChips[curFocus.index];
          if (chip) {
            clearChipTimer();
            setFocus((prev) => ({
              ...prev,
              pendingChipId: null,
              pendingChipTarget: null,
            }));
            applySweetTvChip(curFocus.sweettvSection, chip.id);
          }
          return;
        }
        if (curFocus.zone === 'sweettv_empty') {
          setSweettvFilter('all');
          setSweettvQuery('');
          if (curFocus.sweettvSection !== 'channels') {
            requestSweetTvCatalog(curFocus.sweettvSection, 'all', sweettvSort, '', 0);
          }
          return;
        }
        if (curFocus.zone === 'sweettv_grid') {
          const item = sweettvItems[curFocus.index];
          if (!item) return;
          stopLiveHeroPreview();
          const isChannel =
            curFocus.sweettvSection === 'channels' ||
            (item.channelId === undefined && channels.some((c) => c.id === item.id));
          if (isChannel) {
            setGuideReturnContext(null);
            guideReturnContextRef.current = null;
            lastPlayerModeRef.current = 'live';
            timeline.sendOptimisticCommand((txId) => ({
              type: 'PLAY_CHANNEL',
              txId,
              channelId: item.id,
            }));
            setFocus((p) => ({
              ...p,
              previousScreen: 'sweettv',
              screen: 'player',
              zone: 'player_transport',
              index: 2,
            }));
            return;
          }
          // Route EpgRecord search selections (item.channelId + item.startMs) directly to Guide modal
          if (item.channelId) {
            const targetChannel: ChannelSummary =
              channels.find((c) => c.id === item.channelId) ?? {
                id: item.channelId,
                number: 0,
                title: item.subtitle ?? item.title,
                logoUri: item.posterUri,
                archiveHours: 168,
              };
            const isFallbackChannel = !channels.some((c) => c.id === item.channelId);
            const dayOffset =
              item.startMs !== undefined
                ? computeDayOffset(item.startMs, clockNowMsRef.current)
                : 0;
            openChannelGuide(targetChannel, {
              dayOffset,
              programId: item.id,
              startMs: item.startMs,
              isFallbackChannel,
            });
            return;
          }
          const detailKey = buildDetailCacheKey(
            systemRef.current.lang,
            systemRef.current.qualityCap,
            'sweettv',
            item.id
          );
          const cachedDetailEntry = getCachedDetailEntry(detailKey);
          const detailAge = cachedDetailEntry
            ? Math.max(0, Date.now() - cachedDetailEntry.fetchedAtMs)
            : Number.POSITIVE_INFINITY;
          const cachedDetail =
            cachedDetailEntry && detailAge < VOD_DETAIL_SWR_MS
              ? cachedDetailEntry.item
              : undefined;
          const hydratedItem = cachedDetail ? { ...item, ...cachedDetail } : item;
          detailUserTouchedSeasonRef.current = false;
          setDetailItemId(hydratedItem.id);
          setDetailItemSnapshot(hydratedItem);
          const isSeriesLike =
            hydratedItem.kind === 'series' ||
            hydratedItem.kind === 'show_tv' ||
            hydratedItem.kind === 'show_vod';
          const missingFields =
            (isSeriesLike && hydratedItem.seasons === undefined) ||
            !hydratedItem.description ||
            hydratedItem.description.trim().length === 0;
          const staleDetail = cachedDetail !== undefined && detailAge >= VOD_DETAIL_FRESH_MS;
          if (missingFields || staleDetail) {
            const txId = timeline.allocateTxId();
            activeDetailTxIdRef.current = txId;
            setVodDetailLoading(missingFields);
            bridge.sendCommand({
              type: 'LOAD_VOD_DETAIL',
              txId,
              appId: 'sweettv',
              itemId: hydratedItem.id,
            });
          } else {
            activeDetailTxIdRef.current = 0;
            setVodDetailLoading(false);
          }
          if (isSeriesLike) {
            const nextUp = resolveNextUpForShell(hydratedItem, system.resumePositions);
            setDetailSeasonIndex(nextUp?.seasonIndex ?? 0);
            setFocus((p) => openModalFocus(p, 'series_detail', 'actions', 0));
          } else {
            setFocus((p) => openModalFocus(p, 'movie_detail', 'actions', 0));
          }
          return;
        }
      }

      // YouTube screen OK
      if (curFocus.screen === 'youtube') {
        if (curFocus.zone === 'youtube_rail') {
          clearRailTimer();
          setYoutubeSettling(false);
          const sec = YOUTUBE_SECTIONS[curFocus.index] ?? 'recommendations';
          setYoutubeNavStack([]);
          setYoutubeFilter('all');
          requestYouTubeCatalog(sec, undefined, 'all', youtubeQuery, 0);
          setFocus((p) => ({
            ...p,
            youtubeSection: sec,
            youtubeRailIndex: curFocus.index,
            zone: sec === 'search' ? 'youtube_header' : 'youtube_grid',
            index: 0,
            gridScrollRow: 0,
          }));
          return;
        }
        if (curFocus.zone === 'youtube_header') {
          if (curFocus.index === 0) {
            setSearchInputTarget('youtube');
            setSearchDraft(youtubeQuery);
            setFocus((p) => openModalFocus(p, 'search_input', 'list', 0));
          } else if (curFocus.index === 1) {
            const profiles = system.ytProfiles ?? [];
            if (profiles.length > 1) {
              const curPIdx = profiles.findIndex(
                (p) => p.id === system.activeYtProfileId
              );
              const nextProfile = profiles[(curPIdx + 1) % profiles.length];
              bridge.sendCommand({
                type: 'SET_SYSTEM_PREF',
                txId: timeline.allocateTxId(),
                activeYtProfileId: nextProfile.id,
              });
              requestYouTubeCatalog(
                curFocus.youtubeSection,
                undefined,
                youtubeFilter,
                youtubeQuery,
                0
              );
            }
          } else if (curFocus.index === 2 && youtubeNavStack.length > 0) {
            const nextStack = youtubeNavStack.slice(0, -1);
            setYoutubeNavStack(nextStack);
            const parentFolder = nextStack[nextStack.length - 1]?.key;
            requestYouTubeCatalog(
              curFocus.youtubeSection,
              parentFolder,
              youtubeFilter,
              youtubeQuery,
              0
            );
          }
          return;
        }
        if (curFocus.zone === 'youtube_chips') {
          const chip = youtubeChips[curFocus.index];
          if (chip) {
            clearChipTimer();
            setFocus((prev) => ({
              ...prev,
              pendingChipId: null,
              pendingChipTarget: null,
            }));
            applyYouTubeChip(curFocus.youtubeSection, chip.id);
          }
          return;
        }
        if (curFocus.zone === 'youtube_empty') {
          if (youtubeStateCard === 'need_key') {
            bridge.sendCommand({
              type: 'ONBOARDING_ACTION',
              txId: timeline.allocateTxId(),
              service: 'youtube',
              flow: 'keys',
              action: 'start',
            });
          } else if (youtubeStateCard === 'sign_in') {
            bridge.sendCommand({
              type: 'ONBOARDING_ACTION',
              txId: timeline.allocateTxId(),
              service: 'youtube',
              flow: 'signin',
              action: 'start',
            });
          } else {
            const folderId = youtubeNavStack[youtubeNavStack.length - 1]?.key;
            requestYouTubeCatalog(
              curFocus.youtubeSection,
              folderId,
              youtubeFilter,
              youtubeQuery,
              0,
              { force: true }
            );
          }
          return;
        }
        if (curFocus.zone === 'youtube_grid') {
          const item = youtubeCatalog.items[curFocus.index];
          if (!item) return;
          if (item.kind === 'youtube_playlist' || item.kind === 'youtube_channel') {
            const nextStack = [...youtubeNavStack, { key: item.id, title: item.title }];
            setYoutubeNavStack(nextStack);
            setYoutubeFilter('all');
            requestYouTubeCatalog(
              curFocus.youtubeSection,
              item.id,
              'all',
              youtubeQuery,
              0
            );
            setFocus((p) => ({ ...p, index: 0, gridScrollRow: 0 }));
            return;
          }
          setGuideReturnContext(null);
          guideReturnContextRef.current = null;
          lastPlayerModeRef.current = 'vod';
          timeline.sendOptimisticCommand((txId) => ({
            type: 'PLAY_CONTENT',
            txId,
            source: 'youtube',
            contentId: item.id,
          }));
          setFocus((p) => ({
            ...p,
            previousScreen: 'youtube',
            screen: 'player',
            zone: 'player_transport',
            index: 2,
          }));
        }
      }
    },
    [
      activeOnboardingDoc,
      applySweetTvChip,
      applyYouTubeChip,
      bridge,
      cast.owner,
      channels,
      clearChipTimer,
      clearRailTimer,
      detailItem,
      detailSeasonIndex,
      ensureGuideDaySubscribed,
      getCachedDetailEntry,
      guideChannel,
      guideDayOffset,
      guideDayTabs,
      guideRows,
      locale,
      openApp,
      openChannelGuide,
      quickResume,
      requestSweetTvCatalog,
      requestYouTubeCatalog,
      restoreGuideFromContext,
      searchInputTarget,
      selectedLanguageId,
      showToast,
      stopLiveHeroPreview,
      sweettvChips,
      sweettvFilter,
      sweettvItems,
      sweettvQuery,
      sweettvSort,
      system.activeYtProfileId,
      system.resumePositions,
      system.ytProfiles,
      timeline,
      youtubeCatalog.items,
      youtubeChips,
      youtubeFilter,
      youtubeNavStack,
      youtubeQuery,
      youtubeStateCard,
    ]
  );

  // Master Key Dispatcher
  const dispatchKey = useCallback(
    (rawKey: NavigationKey | string) => {
      resetIdleTimer();
      const cur = focusRef.current;

      // CJ-2 Wake-only first key: when Home is idle-dimmed, the first key press
      // wakes Home to active state and consumes the key without triggering any action.
      if (cur.idleDimmed && cur.screen === 'home') {
        setFocus((prev) => (prev.idleDimmed ? { ...prev, idleDimmed: false } : prev));
        return;
      }

      if (/^[0-9]$/.test(rawKey)) {
        pushDigit(rawKey);
        return;
      }

      const key = rawKey as NavigationKey;

      // Global shortcuts
      if (key === 'PLAY_PAUSE') {
        if (timeline.effectiveSnapshot.mode !== 'idle') {
          timeline.sendOptimisticCommand((txId) => ({
            type: 'SET_PAUSED',
            txId,
            paused: !timeline.effectiveSnapshot.paused,
          }));
        }
        return;
      }

      if (key === 'MUTE') {
        timeline.sendOptimisticCommand((txId) => ({
          type: 'SET_VOLUME',
          txId,
          muted: !timeline.effectiveSnapshot.muted,
        }));
        return;
      }

      if (key === 'INFO') {
        if (cur.screen === 'player') {
          if (getActiveModal(cur) === 'player_info') {
            setFocus((p) => closeTopModalFocus(p));
          } else {
            setFocus((p) => openModalFocus(p, 'player_info', 'actions', 0));
          }
          return;
        }
        if (
          cur.screen === 'sweettv' &&
          cur.zone === 'sweettv_grid' &&
          cur.sweettvSection === 'channels' &&
          !getActiveModal(cur)
        ) {
          const item = sweettvItemsRef.current[cur.index];
          const ch = channelsRef.current.find((c) => c.id === item?.id);
          if (ch) {
            openChannelGuide(ch);
            return;
          }
        }
      }

      if (key === 'PREV' || key === 'NEXT') {
        if (timeline.effectiveSnapshot.mode !== 'idle') {
          bridge.sendCommand({
            type: 'STEP_PROGRAM',
            txId: timeline.allocateTxId(),
            direction: key === 'PREV' ? 'prev' : 'next',
          });
          return;
        }
      }

      // YouTube folder BACK pops navStack
      if (
        key === 'BACK' &&
        cur.screen === 'youtube' &&
        !getActiveModal(cur) &&
        youtubeNavStackRef.current.length > 0
      ) {
        const nextStack = youtubeNavStackRef.current.slice(0, -1);
        setYoutubeNavStack(nextStack);
        const parentFolder = nextStack[nextStack.length - 1]?.key;
        requestYouTubeCatalog(
          cur.youtubeSection,
          parentFolder,
          'all',
          youtubeQueryRef.current,
          0
        );
        setYoutubeFilter('all');
        setFocus((p) => ({ ...p, index: 0, gridScrollRow: 0 }));
        return;
      }

      if (key === 'OK') {
        handleOkAction(cur);
        return;
      }

      const activeModalNow = getActiveModal(cur);
      const modalCounts = (() => {
        if (activeModalNow === 'guide') {
          return {
            tabs: guideDayTabs.length,
            actions: 2,
            list: Math.max(1, guideRows.length),
          };
        }
        if (activeModalNow === 'movie_detail') {
          return { tabs: 0, actions: 4, list: 0 };
        }
        if (activeModalNow === 'series_detail') {
          const seasons = detailItem?.seasons ?? [];
          const activeSeason = seasons[detailSeasonIndex] ?? seasons[0];
          const eps = activeSeason?.episodes ?? [];
          const collapsedCount = collapseComingSoonEpisodes(
            eps,
            t(locale, 'common.soon')
          ).length;
          return {
            tabs: seasons.length,
            actions: 3,
            list: Math.max(1, collapsedCount),
          };
        }
        if (activeModalNow === 'settings') return { tabs: 0, actions: 0, list: 12 };
        if (activeModalNow === 'cec') return { tabs: 0, actions: 0, list: 4 };
        if (activeModalNow === 'accounts') return { tabs: 0, actions: 0, list: 4 };
        if (activeModalNow === 'webapps') return { tabs: 0, actions: 0, list: 5 };
        if (activeModalNow === 'search_input') {
          return { tabs: 0, actions: 0, list: 35 };
        }
        return { tabs: 0, actions: 1, list: 0 };
      })();

      const effSnap = timeline.effectiveSnapshot;
      const isLiveOrArchive =
        effSnap.mode === 'live' || effSnap.mode === 'archive';
      const activeCh = effSnap.channelId
        ? channels.find((c) => c.id === effSnap.channelId)
        : undefined;

      const ctx: FocusContext = {
        homeResumeCount: quickResume.length,
        sweettvHeaderCount:
          cur.sweettvSection === 'channels' && sweettvItems.length > 0 ? 4 : 3,
        sweettvChipsCount: sweettvChips.length,
        sweettvCardsCount: sweettvItems.length,
        sweettvHasEmptyCta:
          cur.sweettvSection !== 'channels' || sweettvQuery.length > 0,
        youtubeChipsCount: youtubeChips.length,
        youtubeCardsCount: youtubeCatalog.items.length,
        youtubeHasEmptyCta: youtubeStateCard !== 'none',
        youtubeInFolder: youtubeNavStack.length > 0,
        miniPlayerActive,
        playerSeekable: effSnap.window.seekable,
        playerTransportCount: isLiveOrArchive ? 7 : 6,
        playerSpeedCount: isLiveOrArchive && activeCh ? 7 : 6,
        modalTabsCount: modalCounts.tabs,
        modalActionsCount: modalCounts.actions,
        modalListCount: modalCounts.list,
        langCount: LANGUAGE_CATALOG.length,
        castBlocking: cast.owner !== 'shell',
        onboardingActive: Boolean(activeOnboardingDoc),
      };

      let outcome = stepFocus(cur, key, ctx);

      if (outcome.effect?.type === 'CANCEL_ONBOARDING' && activeOnboardingDoc) {
        bridge.sendCommand({
          type: 'ONBOARDING_ACTION',
          txId: timeline.allocateTxId(),
          service: activeOnboardingDoc.service,
          flow: activeOnboardingDoc.flow,
          action: 'cancel',
        });
      }

      if (outcome.effect?.type === 'NAVIGATE_HOME' || outcome.effect?.type === 'NAVIGATE_BACK_APP') {
        if (cur.screen === 'sweettv' || cur.screen === 'youtube') {
          saveQuickResumeFor(cur.screen);
        }
        stopLiveHeroPreview();
        setGuideReturnContext(null);
        guideReturnContextRef.current = null;
        pendingGuideTargetRef.current = null;
      } else if (
        outcome.effect?.type === 'CLOSE_MODAL' &&
        outcome.effect.modal === 'guide'
      ) {
        if (outcome.state.screen !== 'player') {
          setGuideReturnContext(null);
          guideReturnContextRef.current = null;
        }
        pendingGuideTargetRef.current = null;
      } else if (outcome.effect?.type === 'MINIMIZE_PLAYER') {
        if (guideReturnContextRef.current) {
          outcome = {
            ...outcome,
            state: restoreGuideFromContext(
              guideReturnContextRef.current,
              outcome.state
            ),
          };
        }
      } else if (outcome.effect?.type === 'FLUSH_PENDING_CHIP') {
        clearChipTimer();
        if (outcome.effect.target === 'sweettv') {
          applySweetTvChip(outcome.state.sweettvSection, outcome.effect.chipId);
        } else if (outcome.effect.target === 'youtube') {
          applyYouTubeChip(outcome.state.youtubeSection, outcome.effect.chipId);
        }
      } else if (outcome.effect?.type === 'CANCEL_PENDING_CHIP') {
        clearChipTimer();
        setSweettvSettling(false);
        setYoutubeSettling(false);
      }

      // Settle-to-Render Skeleton Navigation for rail and category/genre chips:
      // Focus highlight moves immediately (0ms), content area enters skeleton state,
      // and a single commit runs after 280ms settle (or immediately on OK / entering grid).
      if (
        outcome.state.screen === 'sweettv' &&
        outcome.state.sweettvSection !== cur.sweettvSection
      ) {
        stopLiveHeroPreview();
        const nextSec = outcome.state.sweettvSection;
        const defaultFilter = nextSec === 'channels' ? 'main' : 'all';
        outcome = { ...outcome, state: { ...outcome.state, gridScrollRow: 0 } };
        scheduleSweetTvRailLoad(nextSec, defaultFilter);
      } else if (
        cur.screen === 'sweettv' &&
        cur.zone === 'sweettv_rail' &&
        outcome.state.zone !== 'sweettv_rail'
      ) {
        flushRailTimer();
      } else if (
        outcome.state.screen === 'sweettv' &&
        outcome.state.zone === 'sweettv_chips' &&
        (cur.zone === 'sweettv_chips' && outcome.state.index !== cur.index)
      ) {
        const chip = sweettvChips[outcome.state.index];
        if (chip) {
          scheduleSweetTvChip(outcome.state.sweettvSection, chip.id);
          outcome = {
            ...outcome,
            state: {
              ...outcome.state,
              pendingChipId: chip.id,
              pendingChipTarget: 'sweettv',
            },
          };
        }
      }

      if (
        outcome.state.screen === 'youtube' &&
        outcome.state.youtubeSection !== cur.youtubeSection
      ) {
        outcome = { ...outcome, state: { ...outcome.state, gridScrollRow: 0 } };
        scheduleYouTubeRailLoad(outcome.state.youtubeSection);
      } else if (
        cur.screen === 'youtube' &&
        cur.zone === 'youtube_rail' &&
        outcome.state.zone !== 'youtube_rail'
      ) {
        flushRailTimer();
      } else if (
        outcome.state.screen === 'youtube' &&
        outcome.state.zone === 'youtube_chips' &&
        (cur.zone === 'youtube_chips' && outcome.state.index !== cur.index)
      ) {
        const chip = youtubeChips[outcome.state.index];
        if (chip) {
          scheduleYouTubeChip(outcome.state.youtubeSection, chip.id);
          outcome = {
            ...outcome,
            state: {
              ...outcome.state,
              pendingChipId: chip.id,
              pendingChipTarget: 'youtube',
            },
          };
        }
      }

      focusRef.current = outcome.state;
      setFocus(outcome.state);
    },
    [
      activeOnboardingDoc,
      applySweetTvChip,
      applyYouTubeChip,
      bridge,
      cast.owner,
      channels,
      clearChipTimer,
      detailItem?.seasons,
      detailSeasonIndex,
      flushRailTimer,
      guideDayTabs.length,
      guideRows.length,
      handleOkAction,
      miniPlayerActive,
      openChannelGuide,
      pushDigit,
      quickResume.length,
      requestSweetTvCatalog,
      requestYouTubeCatalog,
      resetIdleTimer,
      restoreGuideFromContext,
      saveQuickResumeFor,
      scheduleSweetTvChip,
      scheduleSweetTvRailLoad,
      scheduleYouTubeChip,
      scheduleYouTubeRailLoad,
      stopLiveHeroPreview,
      sweettvChips,
      sweettvItems.length,
      sweettvQuery,
      sweettvSort,
      timeline,
      youtubeCatalog.items.length,
      youtubeChips,
      youtubeNavStack.length,
      youtubeQuery,
      youtubeStateCard,
    ]
  );

  // Ref to latest dispatchKey so bridge.onEvent callback stays stable
  const dispatchKeyRef = useRef(dispatchKey);
  dispatchKeyRef.current = dispatchKey;

  // Subscribe to TvOsHostBridge events synchronously on mount so QuickJS/MockCore
  // initial replay and immediate KEY_INPUT events are never missed.
  useLayoutEffect(() => {
    const handleEvent = (event: TvOsHostEvent) => {
      switch (event.type) {
        case 'WELCOME': {
          setChannels(event.channels);
          lastPlayerModeRef.current = event.player.mode;
          timeline.onWelcomeSnapshot(event.player);
          break;
        }
        case 'PLAYER_STATE': {
          const prevMode = lastPlayerModeRef.current;
          lastPlayerModeRef.current = event.player.mode;
          timeline.onPlayerSnapshot(event.player);

          const activeGuideCtx = guideReturnContextRef.current;
          if (
            activeGuideCtx &&
            event.player.mode !== 'idle' &&
            ((event.player.channelId &&
              event.player.channelId !== activeGuideCtx.channelId) ||
              event.player.mode === 'vod')
          ) {
            setGuideReturnContext(null);
            guideReturnContextRef.current = null;
          }

          if (
            prevMode !== 'idle' &&
            event.player.mode === 'idle' &&
            focusRef.current.screen === 'player'
          ) {
            const cur = focusRef.current;
            const baseState: FocusState = {
              ...cur,
              screen: cur.previousScreen,
              zone:
                cur.previousScreen === 'sweettv'
                  ? sweettvItemsRef.current.length > 0
                    ? 'sweettv_grid'
                    : 'sweettv_rail'
                  : cur.previousScreen === 'youtube'
                    ? youtubeCatalogRef.current.items.length > 0
                      ? 'youtube_grid'
                      : 'youtube_rail'
                    : 'home_apps',
              index: 0,
            };
            if (guideReturnContextRef.current) {
              setFocus(
                restoreGuideFromContext(guideReturnContextRef.current, baseState)
              );
            } else {
              setFocus(baseState);
            }
          }
          break;
        }
        case 'EPG_SLICE': {
          if (
            event.requestId !== undefined &&
            event.requestId < activeEpgReqIdRef.current
          ) {
            break;
          }
          setEpgByChannel((prev) => ({
            ...prev,
            [event.channelId]: mergeEpgPrograms(
              prev[event.channelId] ?? [],
              event.programs
            ),
          }));
          if (
            event.channelId === guideChannelIdRef.current &&
            !event.revalidating
          ) {
            setEpgLoading(false);
          }
          break;
        }
        case 'COMMAND_ERROR': {
          timeline.onCommandError({
            txId: event.txId,
            code: event.code,
            message: event.message,
          });
          break;
        }
        case 'SYSTEM_STATE': {
          const prevSys = systemRef.current;
          const nextSys = event.system;
          const favChanged =
            JSON.stringify(prevSys.favourites) !==
            JSON.stringify(nextSys.favourites);
          const resumeChanged =
            JSON.stringify(prevSys.resumePositions) !==
            JSON.stringify(nextSys.resumePositions);
          const ytProfileChanged =
            prevSys.activeYtProfileId !== nextSys.activeYtProfileId;
          const localeOrCapChanged =
            prevSys.lang !== nextSys.lang ||
            prevSys.qualityCap !== nextSys.qualityCap;

          if (localeOrCapChanged) {
            detailByIdRef.current.clear();
          }

          if (favChanged || resumeChanged || ytProfileChanged) {
            for (const key of Array.from(catalogCacheRef.current.keys())) {
              const parsed = JSON.parse(key) as [string, string, ...unknown[]];
              const appId = parsed[0];
              const section = parsed[1];
              if (
                (favChanged && appId === 'sweettv' && section === 'favourites') ||
                (resumeChanged && appId === 'sweettv' && section === 'continue') ||
                (ytProfileChanged && appId === 'youtube')
              ) {
                catalogCacheRef.current.delete(key);
                const prefix = `${key}@`;
                for (const pKey of Array.from(attemptedPaginationOffsetsRef.current)) {
                  if (pKey.startsWith(prefix)) {
                    attemptedPaginationOffsetsRef.current.delete(pKey);
                  }
                }
              }
            }
          }

          setSystem(nextSys);
          setSelectedLanguageId((curId) =>
            nextSys.lang !== resolveLanguageOption(curId).coreLocale
              ? nextSys.lang
              : curId
          );

          if (favChanged) {
            const nextFavSet = new Set(nextSys.favourites);
            const isItemFav = (it: VodCatalogItem) => {
              const prefix =
                it.kind === 'show_tv' || it.kind === 'show_vod' ? 'show:' : 'vod:';
              return nextFavSet.has(`${prefix}${it.id}`);
            };
            setDetailItemSnapshot((prev) =>
              prev ? { ...prev, favourite: isItemFav(prev) } : prev
            );
            setSweettvCatalog((prev) => ({
              ...prev,
              items: prev.items.map((it) => ({ ...it, favourite: isItemFav(it) })),
            }));
          }

          const cur = focusRef.current;
          if (
            cur.screen === 'sweettv' &&
            cur.sweettvSection !== 'channels' &&
            (localeOrCapChanged ||
              (favChanged && cur.sweettvSection === 'favourites') ||
              (resumeChanged && cur.sweettvSection === 'continue'))
          ) {
            requestSweetTvCatalog(
              cur.sweettvSection,
              sweettvFilterRef.current,
              sweettvSortRef.current,
              sweettvQueryRef.current,
              0,
              {
                force:
                  (favChanged && cur.sweettvSection === 'favourites') ||
                  (resumeChanged && cur.sweettvSection === 'continue'),
                localeOverride: nextSys.lang,
                qualityCapOverride: nextSys.qualityCap,
              }
            );
          } else if (
            cur.screen === 'youtube' &&
            (localeOrCapChanged || ytProfileChanged)
          ) {
            const folderId =
              youtubeNavStackRef.current[youtubeNavStackRef.current.length - 1]?.key;
            requestYouTubeCatalog(
              cur.youtubeSection,
              folderId,
              youtubeFilterRef.current,
              youtubeQueryRef.current,
              0,
              {
                force: ytProfileChanged,
                localeOverride: nextSys.lang,
                qualityCapOverride: nextSys.qualityCap,
              }
            );
          }
          break;
        }
        case 'CAST_STATE': {
          setCast(event.cast);
          break;
        }
        case 'ONBOARDING_STATE': {
          setOnboardingDocs(event.docs);
          break;
        }
        case 'QUICK_RESUME_LIST': {
          setQuickResume(event.capsules);
          break;
        }
        case 'CATALOG_SLICE': {
          const cur = focusRef.current;
          const reqMeta =
            event.requestId !== undefined
              ? inFlightCatalogReqByIdRef.current.get(event.requestId)
              : undefined;
          if (event.requestId !== undefined && !event.revalidating) {
            inFlightCatalogReqByIdRef.current.delete(event.requestId);
          }
          const fetchedAtMs = event.fetchedAtMs ?? Date.now();

          if (event.source === 'sweettv') {
            const hasExplicitKeyFields =
              event.filter !== undefined ||
              event.sort !== undefined ||
              event.query !== undefined;
            const resolvedKey = hasExplicitKeyFields
              ? buildCatalogCacheKey({
                  appId: 'sweettv',
                  section: event.section,
                  chipId: event.filter ?? 'all',
                  sortId: event.sort ?? 'popular',
                  query: event.query ?? '',
                  locale: systemRef.current.lang,
                  qualityCap: systemRef.current.qualityCap,
                })
              : reqMeta?.cacheKey ??
                buildCatalogCacheKey({
                  appId: 'sweettv',
                  section: event.section,
                  chipId:
                    event.section === cur.sweettvSection
                      ? sweettvFilterRef.current
                      : 'all',
                  sortId:
                    event.section === cur.sweettvSection
                      ? sweettvSortRef.current
                      : 'popular',
                  query:
                    event.section === cur.sweettvSection
                      ? sweettvQueryRef.current
                      : '',
                  locale: systemRef.current.lang,
                  qualityCap: systemRef.current.qualityCap,
                });

            const existingEntry = catalogCacheRef.current.get(resolvedKey);
            if (
              event.requestId !== undefined &&
              existingEntry?.requestId !== undefined &&
              event.requestId < existingEntry.requestId
            ) {
              break;
            }

            const hydrateItem = (it: VodCatalogItem): VodCatalogItem => {
              const detailKey = buildDetailCacheKey(
                systemRef.current.lang,
                systemRef.current.qualityCap,
                'sweettv',
                it.id
              );
              const det = detailByIdRef.current.get(detailKey)?.item;
              return det ? { ...it, ...det } : it;
            };
            if (event.offset === 0) {
              const prefix = `${resolvedKey}@`;
              for (const pKey of Array.from(attemptedPaginationOffsetsRef.current)) {
                if (pKey.startsWith(prefix)) {
                  attemptedPaginationOffsetsRef.current.delete(pKey);
                }
              }
            }
            const baseItems =
              event.offset > 0
                ? existingEntry?.items ?? sweettvCatalogRef.current.items
                : [];
            const mergedItems =
              event.offset > 0
                ? deduplicateById([
                    ...baseItems,
                    ...event.items.map(hydrateItem),
                  ])
                : event.items.map(hydrateItem);

            const nextEntry: CatalogCacheEntry = {
              items: mergedItems,
              total: event.total,
              genres: event.genres ?? existingEntry?.genres ?? sweettvCatalogRef.current.genres,
              sortModes:
                event.sortModes ??
                existingEntry?.sortModes ??
                sweettvCatalogRef.current.sortModes,
              categories:
                event.categories ??
                existingEntry?.categories ??
                sweettvCatalogRef.current.categories,
              loading: false,
              error: false,
              fetchedAtMs,
              stale: event.stale,
              revalidating: event.revalidating,
              requestId: event.requestId ?? existingEntry?.requestId,
            };
            setCachedCatalogEntry(resolvedKey, nextEntry);

            const isStaleReq =
              event.requestId !== undefined &&
              event.requestId < activeSweetTvReqIdRef.current;
            const currentViewKey = buildCatalogCacheKey({
              appId: 'sweettv',
              section: cur.sweettvSection,
              chipId: sweettvFilterRef.current,
              sortId: sweettvSortRef.current,
              query: sweettvQueryRef.current,
              locale: systemRef.current.lang,
              qualityCap: systemRef.current.qualityCap,
            });
            const matchesCurrentView =
              resolvedKey === currentViewKey ||
              (!hasExplicitKeyFields &&
                !reqMeta &&
                event.section === cur.sweettvSection);

            if (!isStaleReq && matchesCurrentView) {
              // Preserve focused item by ID across silent SWR refreshes
              if (
                cur.screen === 'sweettv' &&
                cur.zone === 'sweettv_grid' &&
                cur.sweettvSection !== 'channels' &&
                cur.sweettvSection !== 'favourites'
              ) {
                const focusedId = sweettvItemsRef.current[cur.index]?.id;
                if (focusedId) {
                  const newIdx = nextEntry.items.findIndex((it) => it.id === focusedId);
                  if (newIdx >= 0 && newIdx !== cur.index) {
                    const { cols, visibleRows } = getSweetTvGridGeometry(
                      cur.sweettvSection,
                      miniPlayerActiveRef.current
                    );
                    setFocus((p) => ({
                      ...p,
                      index: newIdx,
                      gridScrollRow: computeGridScrollRow(
                        newIdx,
                        p.gridScrollRow,
                        cols,
                        visibleRows
                      ),
                    }));
                  }
                }
              }
              setSweettvCatalog(nextEntry);
            }
          } else {
            const curFolderId =
              youtubeNavStackRef.current[youtubeNavStackRef.current.length - 1]?.key;
            const hasExplicitKeyFields =
              event.filter !== undefined || event.query !== undefined;
            const matchesCurrentSlot =
              event.section === cur.youtubeSection &&
              (event.folderId ?? '') === (curFolderId ?? '');
            const resolvedKey = hasExplicitKeyFields
              ? buildCatalogCacheKey({
                  appId: 'youtube',
                  section: event.section,
                  folderId: event.folderId,
                  chipId: event.filter ?? 'all',
                  sortId: '',
                  query: event.query ?? '',
                  locale: systemRef.current.lang,
                  qualityCap: systemRef.current.qualityCap,
                })
              : reqMeta?.cacheKey ??
                buildCatalogCacheKey({
                  appId: 'youtube',
                  section: event.section,
                  folderId: event.folderId,
                  chipId: matchesCurrentSlot ? youtubeFilterRef.current : 'all',
                  sortId: '',
                  query: matchesCurrentSlot ? youtubeQueryRef.current : '',
                  locale: systemRef.current.lang,
                  qualityCap: systemRef.current.qualityCap,
                });

            const existingEntry = catalogCacheRef.current.get(resolvedKey);
            if (
              event.requestId !== undefined &&
              existingEntry?.requestId !== undefined &&
              event.requestId < existingEntry.requestId
            ) {
              break;
            }
            if (event.offset === 0) {
              const prefix = `${resolvedKey}@`;
              for (const pKey of Array.from(attemptedPaginationOffsetsRef.current)) {
                if (pKey.startsWith(prefix)) {
                  attemptedPaginationOffsetsRef.current.delete(pKey);
                }
              }
            }
            const baseItems =
              event.offset > 0
                ? existingEntry?.items ?? youtubeCatalogRef.current.items
                : [];
            const mergedItems =
              event.offset > 0
                ? deduplicateById([...baseItems, ...event.items])
                : event.items;

            const nextEntry: CatalogCacheEntry = {
              items: mergedItems,
              total: event.total,
              genres: event.genres ?? existingEntry?.genres ?? youtubeCatalogRef.current.genres,
              sortModes:
                event.sortModes ??
                existingEntry?.sortModes ??
                youtubeCatalogRef.current.sortModes,
              categories:
                event.categories ??
                existingEntry?.categories ??
                youtubeCatalogRef.current.categories,
              loading: false,
              error: false,
              fetchedAtMs,
              stale: event.stale,
              revalidating: event.revalidating,
              requestId: event.requestId ?? existingEntry?.requestId,
            };
            setCachedCatalogEntry(resolvedKey, nextEntry);

            const isStaleReq =
              event.requestId !== undefined &&
              event.requestId < activeYouTubeReqIdRef.current;
            const currentViewKey = buildCatalogCacheKey({
              appId: 'youtube',
              section: cur.youtubeSection,
              folderId: curFolderId,
              chipId: youtubeFilterRef.current,
              sortId: '',
              query: youtubeQueryRef.current,
              locale: systemRef.current.lang,
              qualityCap: systemRef.current.qualityCap,
            });
            const matchesCurrentView =
              resolvedKey === currentViewKey ||
              (!hasExplicitKeyFields && !reqMeta && matchesCurrentSlot);

            if (!isStaleReq && matchesCurrentView) {
              if (cur.screen === 'youtube' && cur.zone === 'youtube_grid') {
                const focusedId = youtubeCatalogRef.current.items[cur.index]?.id;
                if (focusedId) {
                  const newIdx = nextEntry.items.findIndex((it) => it.id === focusedId);
                  if (newIdx >= 0 && newIdx !== cur.index) {
                    const cols = miniPlayerActiveRef.current ? 3 : 4;
                    setFocus((p) => ({
                      ...p,
                      index: newIdx,
                      gridScrollRow: computeGridScrollRow(newIdx, p.gridScrollRow, cols, 2),
                    }));
                  }
                }
              }
              setYoutubeCatalog(nextEntry);
            }
          }
          break;
        }
        case 'VOD_DETAIL': {
          const detailKey = buildDetailCacheKey(
            systemRef.current.lang,
            systemRef.current.qualityCap,
            event.appId,
            event.item.id
          );
          setCachedDetailEntry(detailKey, {
            item: event.item,
            fetchedAtMs: event.fetchedAtMs ?? Date.now(),
          });

          const isStaleDetailTx =
            activeDetailTxIdRef.current > 0 &&
            event.txId > 0 &&
            event.txId < activeDetailTxIdRef.current;

          if (!isStaleDetailTx && detailItemIdRef.current === event.item.id) {
            const prevHadSeasons = Boolean(
              detailItemSnapshotRef.current?.seasons &&
                detailItemSnapshotRef.current.seasons.length > 0
            );
            setDetailItemSnapshot((prev) =>
              prev && prev.id === event.item.id
                ? { ...prev, ...event.item }
                : event.item
            );
            if (!event.revalidating) {
              setVodDetailLoading(false);
            }
            if (
              !detailUserTouchedSeasonRef.current &&
              !prevHadSeasons &&
              event.item.seasons &&
              event.item.seasons.length > 0
            ) {
              const nextUp = resolveNextUpForShell(
                event.item,
                systemRef.current.resumePositions
              );
              setDetailSeasonIndex(nextUp?.seasonIndex ?? 0);
            }
          }
          if (event.appId === 'sweettv') {
            setSweettvCatalog((prev) => {
              if (!prev.items.some((i) => i.id === event.item.id)) {
                return prev;
              }
              return {
                ...prev,
                items: prev.items.map((i) =>
                  i.id === event.item.id ? { ...i, ...event.item } : i
                ),
              };
            });
          } else {
            setYoutubeCatalog((prev) => {
              if (!prev.items.some((i) => i.id === event.item.id)) {
                return prev;
              }
              return {
                ...prev,
                items: prev.items.map((i) =>
                  i.id === event.item.id ? { ...i, ...event.item } : i
                ),
              };
            });
          }
          for (const [k, entry] of catalogCacheRef.current.entries()) {
            const parsed = JSON.parse(k) as [string, ...unknown[]];
            if (parsed[0] !== event.appId) continue;
            if (entry.items.some((i) => i.id === event.item.id)) {
              catalogCacheRef.current.set(k, {
                ...entry,
                items: entry.items.map((i) =>
                  i.id === event.item.id ? { ...i, ...event.item } : i
                ),
              });
            }
          }
          break;
        }
        case 'TEXT_INPUT': {
          setSearchDraft(event.text);
          if (event.submit) {
            const cur = focusRef.current;
            const target =
              cur.screen === 'youtube'
                ? 'youtube'
                : cur.screen === 'sweettv'
                  ? 'sweettv'
                  : searchInputTargetRef.current;
            if (target === 'youtube') {
              setYoutubeQuery(event.text);
              const folderId =
                youtubeNavStackRef.current[youtubeNavStackRef.current.length - 1]?.key;
              requestYouTubeCatalog(
                cur.youtubeSection,
                folderId,
                youtubeFilterRef.current,
                event.text,
                0
              );
            } else {
              setSweettvQuery(event.text);
              if (cur.screen === 'home') {
                setSweettvFilter('all');
                requestSweetTvCatalog(
                  'search',
                  'all',
                  sweettvSortRef.current,
                  event.text,
                  0
                );
                setFocus((p) => ({
                  ...p,
                  screen: 'sweettv',
                  previousScreen: 'sweettv',
                  sweettvSection: 'search',
                  sweettvRailIndex: SWEETTV_SECTIONS.indexOf('search'),
                  zone: 'sweettv_grid',
                  index: 0,
                  gridScrollRow: 0,
                  modalStack: [],
                }));
                break;
              }
              if (cur.sweettvSection !== 'channels') {
                requestSweetTvCatalog(
                  cur.sweettvSection,
                  sweettvFilterRef.current,
                  sweettvSortRef.current,
                  event.text,
                  0
                );
              }
            }
            if (getActiveModal(cur) === 'search_input') {
              setFocus((p) =>
                getActiveModal(p) === 'search_input'
                  ? closeTopModalFocus(p)
                  : p
              );
            }
          }
          break;
        }
        case 'KEY_INPUT': {
          dispatchKeyRef.current(event.key);
          break;
        }
        default:
          break;
      }
    };

    const unsub = bridge.onEvent(handleEvent);
    return () => {
      if (typeof unsub === 'function') {
        unsub();
      }
      if (chipTimerRef.current !== null) clearTimeout(chipTimerRef.current);
      if (railTimerRef.current !== null) clearTimeout(railTimerRef.current);
      if (previewTimerRef.current !== null) clearTimeout(previewTimerRef.current);
      if (digitTimerRef.current !== null) clearTimeout(digitTimerRef.current);
      if (idleTimerRef.current !== null) clearTimeout(idleTimerRef.current);
    };
  }, [
    bridge,
    requestSweetTvCatalog,
    requestYouTubeCatalog,
    restoreGuideFromContext,
    setCachedCatalogEntry,
    setCachedDetailEntry,
    timeline.onCommandError,
    timeline.onPlayerSnapshot,
    timeline.onWelcomeSnapshot,
  ]);

  const setLocale = useCallback(
    (lang: LocaleCode) => {
      setSelectedLanguageId(lang);
      bridge.sendCommand({
        type: 'SET_SYSTEM_PREF',
        txId: timeline.allocateTxId(),
        lang,
      });
    },
    [bridge, timeline]
  );

  return {
    locale,
    selectedLanguageId,
    system,
    cast,
    onboardingDocs,
    activeOnboardingDoc,
    channels,
    epgByChannel,
    allPrograms,
    quickResume,
    focus,
    activeModal,
    timeline,
    miniPlayerActive,
    toast,
    clockNowMs,

    sweettvFilter,
    sweettvPendingFilter:
      focus.pendingChipTarget === 'sweettv' ? focus.pendingChipId : null,
    sweettvSort,
    sweettvQuery,
    sweettvChips,
    sweettvItems,
    sweettvChannelsFiltered,
    sweettvTotal: sweettvCatalog.total,
    sweettvLoading: sweettvCatalog.loading,
    sweettvSettling,
    sweettvLivePreviewChannelId,

    guideChannel,
    guideDay,
    guideDayOffset,
    guideDayTabs,
    guideRows,
    guideReturnContext,
    epgLoading,
    detailItem,
    detailSeasonIndex,
    vodDetailLoading,

    youtubeFilter,
    youtubePendingFilter:
      focus.pendingChipTarget === 'youtube' ? focus.pendingChipId : null,
    youtubeQuery,
    youtubeNavStack,
    youtubeChips,
    youtubeItems: youtubeCatalog.items,
    youtubeTotal: youtubeCatalog.total,
    youtubeLoading: youtubeCatalog.loading,
    youtubeSettling,
    youtubeError: youtubeCatalog.error,
    youtubeStateCard,

    searchInputTarget,
    searchDraft,

    dispatchKey,
    openApp: (app) => openApp(app),
    setLocale,
  };
}

function deduplicateById(items: VodCatalogItem[]): VodCatalogItem[] {
  const seen = new Set<string>();
  const out: VodCatalogItem[] = [];
  for (const item of items) {
    if (!seen.has(item.id)) {
      seen.add(item.id);
      out.push(item);
    }
  }
  return out;
}
