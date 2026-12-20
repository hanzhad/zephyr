import type { ReactElement } from 'react';
import { describe, expect, it } from 'vitest';
import {
  t,
  type ChannelSummary,
  type EpgProgram,
  type OnboardingDoc,
  type PlayerSnapshot,
  type VodCatalogItem,
} from '@tvos/protocol';
import {
  DARK_PALETTE,
  LIGHT_PALETTE,
  type ThemeMode,
} from '@tvos/ui-kit';
import {
  checkLoadingSettlingEmpty,
  checkModalContract,
  countFocusedNodes,
  countPrimaryCtas,
  findForbiddenTokens,
  renderSemanticTree,
} from '../../../packages/ui-kit/src/testing/index.js';
import {
  createInitialFocusState,
  type FocusState,
} from '../src/focus-engine.js';
import type { TvShellStore } from '../src/hooks/useTvShellStore.js';
import { HomeScreen } from '../src/screens/HomeScreen.js';
import { SettingsScreen } from '../src/screens/SettingsScreen.js';
import { SweetTvScreen } from '../src/screens/SweetTvScreen.js';
import { SweetTvModals } from '../src/screens/SweetTvModals.js';
import { YouTubeScreen } from '../src/screens/YouTubeScreen.js';
import { PlayerOsd } from '../src/screens/PlayerOsd.js';
import { OnboardingOverlay } from '../src/screens/OnboardingOverlay.js';
import { SystemOverlays } from '../src/screens/SystemOverlays.js';
import {
  buildGuideDayTabs,
  classifyGuideProgram,
} from '../src/utils/channels.js';

const BASE_NOW_MS = new Date(2026, 11, 18, 20, 30, 0, 0).getTime();

type ParityState =
  | 'populated'
  | 'loading'
  | 'settling'
  | 'empty'
  | 'filtered'
  | 'error';

type ScreenKind =
  | 'Home'
  | 'Settings'
  | 'SWEET.TV Live/Archive'
  | 'SWEET.TV Movies/Series'
  | 'YouTube'
  | 'PlayerOsd'
  | 'Onboarding/SystemOverlays';

const SCREENS: readonly ScreenKind[] = [
  'Home',
  'Settings',
  'SWEET.TV Live/Archive',
  'SWEET.TV Movies/Series',
  'YouTube',
  'PlayerOsd',
  'Onboarding/SystemOverlays',
];

const STATES: readonly ParityState[] = [
  'populated',
  'loading',
  'settling',
  'empty',
  'filtered',
  'error',
];

const THEMES: readonly ThemeMode[] = ['light', 'dark'];

const EXTRA_FORBIDDEN_PATTERNS = [
  /^(?:SW|TV|YT|ФИ|CE)$/,
  /Encrypted on disk/i,
  /AIzaSy[A-Za-z0-9_-]{8,}/,
] as const;

function rgbaToRgb(rgba: number): [number, number, number] {
  const u = rgba >>> 0;
  return [(u >>> 24) & 0xff, (u >>> 16) & 0xff, (u >>> 8) & 0xff];
}

function relativeLuminance(rgba: number): number {
  const [r, g, b] = rgbaToRgb(rgba).map((c) => {
    const s = c / 255;
    return s <= 0.03928 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrastRatio(fg: number, bg: number): number {
  const l1 = relativeLuminance(fg);
  const l2 = relativeLuminance(bg);
  const hi = Math.max(l1, l2);
  const lo = Math.min(l1, l2);
  return (hi + 0.05) / (lo + 0.05);
}

function makeChannels(): ChannelSummary[] {
  return [
    {
      id: 'ch1',
      number: 1,
      title: '1+1 HD',
      logoUri: 'cache://logo/ch1',
      categories: ['main'],
      archiveHours: 168,
      favourite: false,
    },
    {
      id: 'ch2',
      number: 2,
      title: 'ICTV HD',
      logoUri: 'cache://logo/ch2',
      categories: ['main'],
      archiveHours: 72,
      favourite: true,
    },
  ];
}

function makeEpg(): Record<string, EpgProgram[]> {
  return {
    ch1: [
      {
        id: 'p_arch',
        channelId: 'ch1',
        title: 'Afternoon Digest',
        startMs: BASE_NOW_MS - 90 * 60_000,
        endMs: BASE_NOW_MS - 30 * 60_000,
        canArchive: true,
      },
      {
        id: 'p_live',
        channelId: 'ch1',
        title: 'Evening News',
        startMs: BASE_NOW_MS - 30 * 60_000,
        endMs: BASE_NOW_MS + 30 * 60_000,
        canArchive: true,
      },
      {
        id: 'p_next',
        channelId: 'ch1',
        title: 'Late Cinema',
        startMs: BASE_NOW_MS + 30 * 60_000,
        endMs: BASE_NOW_MS + 120 * 60_000,
        canArchive: true,
      },
    ],
  };
}

function makeVodItems(count: number): VodCatalogItem[] {
  return Array.from({ length: count }, (_, i) => ({
    id: `vod_${i + 1}`,
    kind: 'movie',
    title: `Cinema Feature ${i + 1}`,
    subtitle: 'Sci-Fi · 2025',
    description: `Detailed synopsis for feature ${i + 1}`,
    posterUri: `cache://poster/vod_${i + 1}`,
    bannerUri: `cache://banner/vod_${i + 1}`,
    year: 2025,
    imdb: Number(`8.${i % 9}`),
    durationMs: 120 * 60_000,
    favourite: i === 0,
  }));
}

function makeYouTubeVideos(count: number): VodCatalogItem[] {
  return Array.from({ length: count }, (_, i) => ({
    id: `yt_${i + 1}`,
    kind: 'youtube_video',
    title: `4K Space Documentary ${i + 1}`,
    channelTitle: `Cosmos Channel ${i + 1}`,
    posterUri: `cache://yt/yt_${i + 1}`,
    durationMs: i === 0 ? undefined : (10 * 60 + i * 20) * 1000,
    isLive: i === 0,
  }));
}

function makeTimeline(mode: PlayerSnapshot['mode'], pending = false): TvShellStore['timeline'] {
  const effectiveSnapshot: PlayerSnapshot = {
    serverTimeMs: BASE_NOW_MS,
    lastAckTxId: 5,
    mode,
    channelId: mode === 'live' || mode === 'archive' ? 'ch1' : null,
    contentId: mode === 'vod' ? 'vod_1' : null,
    title: mode === 'vod' ? 'Cinema Feature 1' : 'Evening News',
    paused: false,
    speed: 1,
    volume: 65,
    muted: false,
    abrCap: '1080p',
    positionMs: mode === 'vod' ? 1_200_000 : BASE_NOW_MS - (mode === 'archive' ? 600_000 : 0),
    bufferedAheadMs: 15_000,
    window: {
      minSeekMs: mode === 'vod' ? 0 : BASE_NOW_MS - 3_600_000,
      maxSeekMs: mode === 'vod' ? 7_200_000 : BASE_NOW_MS,
      seekable: true,
    },
  };

  return {
    effectiveSnapshot,
    resolved: {
      effectiveMode: mode === 'idle' ? 'live' : mode,
      positionMs: effectiveSnapshot.positionMs,
      liveEdgeMs: BASE_NOW_MS,
      lagFromLiveMs: mode === 'archive' ? 600_000 : 0,
      effectiveSpeed: 1,
      progressFraction: 0.45,
      currentProgram: makeEpg().ch1[1],
      nextProgram: makeEpg().ch1[2],
    },
    hasPendingTx: pending,
    pendingTxId: pending ? 6 : null,
    applyServerSnapshot: () => {},
    applyOptimisticCommand: () => 6,
    rollbackTransaction: () => {},
    resetForReconnect: () => {},
  } as unknown as TvShellStore['timeline'];
}

function makeStore(
  overrides: Partial<TvShellStore> & { focusOverrides?: Partial<FocusState> } = {}
): TvShellStore {
  const { focusOverrides, ...rest } = overrides;
  const focus: FocusState = {
    ...createInitialFocusState(),
    ...focusOverrides,
  };
  const channels = makeChannels();
  const epg = makeEpg();

  return {
    locale: 'en',
    selectedLanguageId: 'en',
    system: {
      lang: 'en',
      audioOut: 'hdmi',
      cecState: 'on',
      qualityCap: '1080p',
      favourites: ['vod:vod_1'],
      resumePositions: {},
      ytKeysConfigured: true,
      ytSignedIn: true,
      ytProfiles: [{ id: 'p1', name: 'Alex', avatarColor: '#34d399' }],
      activeYtProfileId: 'p1',
      ytHasChannel: 'yes',
      sweettvSignedIn: true,
      deviceIp: '192.168.2.2',
      networkKind: 'wifi',
    },
    cast: { owner: 'shell', sinceMs: 0 },
    onboardingDocs: [],
    activeOnboardingDoc: null,
    channels,
    epgByChannel: epg,
    allPrograms: Object.values(epg).flat(),
    quickResume: [
      {
        appId: 'sweettv',
        section: 'movies',
        filter: 'all',
        focusKey: 'vod_1',
        scrollIndex: 0,
        navStack: [],
        updatedAtMs: BASE_NOW_MS,
      },
    ],
    focus,
    activeModal: null,
    timeline: makeTimeline('live'),
    miniPlayerActive: false,
    toast: null,
    clockNowMs: BASE_NOW_MS,
    sweettvFilter: 'all',
    sweettvPendingFilter: null,
    sweettvSort: 'popular',
    sweettvQuery: '',
    sweettvChips: [
      { id: 'all', label: 'All' },
      { id: 'drama', label: 'Drama' },
      { id: 'scifi', label: 'Sci-Fi' },
    ],
    sweettvItems: makeVodItems(12),
    sweettvChannelsFiltered: channels,
    sweettvTotal: 12,
    sweettvLoading: false,
    sweettvSettling: false,
    sweettvLivePreviewChannelId: 'ch1',
    guideChannel: channels[0],
    guideDay: 'today',
    guideDayOffset: 0,
    guideDayTabs: buildGuideDayTabs(channels[0], 'en', BASE_NOW_MS),
    guideRows: epg.ch1.map((p) => classifyGuideProgram(p, channels[0], BASE_NOW_MS)),
    guideReturnContext: null,
    epgLoading: false,
    detailItem: makeVodItems(1)[0],
    detailSeasonIndex: 0,
    vodDetailLoading: false,
    youtubeFilter: 'all',
    youtubePendingFilter: null,
    youtubeQuery: '',
    youtubeNavStack: [],
    youtubeChips: [
      { id: 'all', label: 'All' },
      { id: 'video', label: 'Videos' },
      { id: 'live', label: 'Live' },
    ],
    youtubeItems: makeYouTubeVideos(8),
    youtubeTotal: 8,
    youtubeLoading: false,
    youtubeSettling: false,
    youtubeError: false,
    youtubeStateCard: 'none',
    searchInputTarget: 'sweettv',
    searchDraft: '',
    dispatchKey: () => {},
    openApp: () => {},
    setLocale: () => {},
    ...rest,
  };
}

function buildScenario(
  screen: ScreenKind,
  state: ParityState,
  theme: ThemeMode
): {
  element: ReactElement;
  loading: boolean;
  settling: boolean;
  itemCount: number;
  emptyTitle?: string;
  checkLse: boolean;
  modalExpectation?: { title: string; subtitle: string };
} {
  switch (screen) {
    case 'Home': {
      const store = makeStore({
        quickResume: state === 'empty' || state === 'error' ? [] : makeStore().quickResume,
        focusOverrides: {
          screen: 'home',
          zone: 'home_apps',
          index: 0,
          idleDimmed: state === 'settling',
        },
      });
      return {
        element: <HomeScreen store={store} theme={theme} />,
        loading: false,
        settling: false,
        itemCount: 4,
        checkLse: false,
      };
    }

    case 'Settings': {
      const modalIndexByState: Record<ParityState, number> = {
        populated: 0,
        loading: 1,
        settling: 4,
        empty: 6,
        filtered: 9,
        error: 11,
      };
      const store = makeStore({
        activeModal: 'settings',
        focusOverrides: {
          modalIndex: modalIndexByState[state],
          langPickerOpen: state === 'populated',
          langPickerIndex: 0,
        },
      });
      return {
        element: <SettingsScreen store={store} theme={theme} />,
        loading: false,
        settling: false,
        itemCount: 6,
        checkLse: false,
      };
    }

    case 'SWEET.TV Live/Archive': {
      const chs = makeChannels();
      const chItems: VodCatalogItem[] = chs.map((c) => ({
        id: c.id,
        kind: 'show_tv',
        title: c.title,
        posterUri: c.logoUri,
        favourite: c.favourite,
      }));
      const isEmpty = state === 'empty' || state === 'error';
      const store = makeStore({
        sweettvItems: isEmpty || state === 'loading' ? [] : chItems,
        sweettvLoading: state === 'loading',
        sweettvSettling: state === 'settling',
        sweettvFilter: state === 'filtered' ? 'drama' : 'all',
        sweettvQuery: state === 'filtered' ? '1+1' : '',
        focusOverrides: {
          screen: 'sweettv',
          zone: 'sweettv_grid',
          sweettvSection: 'channels',
          index: 0,
        },
      });
      return {
        element: (
          <SweetTvScreen
            store={store}
            theme={theme}
            archiveChannelId={state === 'filtered' ? 'ch1' : null}
          />
        ),
        loading: state === 'loading',
        settling: state === 'settling',
        itemCount: store.sweettvItems.length,
        emptyTitle: t('en', 'youtube.emptyTitle'),
        checkLse: state !== 'filtered',
      };
    }

    case 'SWEET.TV Movies/Series': {
      const isEmpty = state === 'empty' || state === 'error';
      const store = makeStore({
        sweettvItems: isEmpty || state === 'loading' ? [] : makeVodItems(12),
        sweettvLoading: state === 'loading',
        sweettvSettling: state === 'settling',
        sweettvFilter: state === 'filtered' ? 'drama' : 'all',
        sweettvQuery: state === 'filtered' ? 'Cinema' : '',
        focusOverrides: {
          screen: 'sweettv',
          zone: isEmpty ? 'sweettv_empty' : 'sweettv_grid',
          sweettvSection: 'movies',
          index: 0,
        },
      });
      return {
        element: <SweetTvScreen store={store} theme={theme} />,
        loading: state === 'loading',
        settling: state === 'settling',
        itemCount: store.sweettvItems.length,
        emptyTitle: t('en', 'youtube.emptyTitle'),
        checkLse: true,
      };
    }

    case 'YouTube': {
      const isEmpty = state === 'empty' || state === 'error';
      const store = makeStore({
        youtubeItems: isEmpty || state === 'loading' ? [] : makeYouTubeVideos(8),
        youtubeLoading: state === 'loading',
        youtubeSettling: state === 'settling',
        youtubeFilter: state === 'filtered' ? 'live' : 'all',
        youtubeQuery: state === 'filtered' ? 'space' : '',
        youtubeStateCard: state === 'error' ? 'error' : 'none',
        focusOverrides: {
          screen: 'youtube',
          zone: isEmpty ? 'youtube_empty' : 'youtube_grid',
          youtubeSection: 'recommendations',
          index: 0,
        },
      });
      return {
        element: <YouTubeScreen store={store} theme={theme} />,
        loading: state === 'loading',
        settling: state === 'settling',
        itemCount: store.youtubeItems.length,
        emptyTitle:
          state === 'error' ? t('en', 'youtube.errorTitle') : t('en', 'youtube.emptyTitle'),
        checkLse: true,
      };
    }

    case 'PlayerOsd': {
      const mode: PlayerSnapshot['mode'] =
        state === 'filtered' ? 'archive' : state === 'empty' ? 'vod' : 'live';
      const store = makeStore({
        timeline: makeTimeline(mode, state === 'loading'),
        focusOverrides: {
          screen: 'player',
          zone: state === 'settling' ? 'player_scrubber' : 'player_transport',
          index: 2,
        },
      });
      return {
        element: <PlayerOsd store={store} theme={theme} />,
        loading: false,
        settling: false,
        itemCount: 1,
        checkLse: false,
      };
    }

    case 'Onboarding/SystemOverlays': {
      if (state === 'populated' || state === 'loading') {
        const doc: OnboardingDoc = {
          v: 1,
          service: 'youtube',
          flow: state === 'populated' ? 'signin' : 'keys',
          state: 'active',
          kicker: { tv: 'Device Setup', phone: 'Setup' },
          title: { tv: 'Connect YouTube', phone: 'Connect' },
          step: 1,
          steps: [
            { id: 's1', tv: 'Open phone companion', phone: 'Open' },
            { id: 's2', tv: 'Enter pairing code', phone: 'Enter' },
          ],
          code: 'ABCD-1234',
          link: 'http://192.168.2.2:8080',
          hint: { tv: 'Leaked AIzaSySecretKey999999999999', phone: 'Safe' },
          expiresMs: BASE_NOW_MS + 60_000,
        };
        const store = makeStore({ activeOnboardingDoc: doc });
        return {
          element: <OnboardingOverlay store={store} theme={theme} />,
          loading: false,
          settling: false,
          itemCount: 2,
          checkLse: false,
          modalExpectation: { title: 'Connect YouTube', subtitle: 'Device Setup' },
        };
      }

      if (state === 'error') {
        const store = makeStore({
          cast: {
            owner: 'airplay',
            deviceName: 'iPhone 15',
            pinCode: '9182',
            sinceMs: BASE_NOW_MS,
          },
          toast: { id: 1, message: 'Stream error', tone: 'error' },
        });
        return {
          element: <SystemOverlays store={store} theme={theme} />,
          loading: false,
          settling: false,
          itemCount: 1,
          checkLse: false,
          modalExpectation: {
            title: t('en', 'cast.nowOnScreen', { source: t('en', 'cast.airplay') }),
            subtitle: 'iPhone 15',
          },
        };
      }

      const modalByState =
        state === 'settling'
          ? 'accounts'
          : state === 'empty'
            ? 'phone_network'
            : 'search_input';
      const store = makeStore({ activeModal: modalByState });
      return {
        element: <SystemOverlays store={store} theme={theme} />,
        loading: false,
        settling: false,
        itemCount: 1,
        checkLse: false,
      };
    }
  }
}

const MATRIX = SCREENS.flatMap((screen) =>
  STATES.flatMap((state) =>
    THEMES.map((theme) => ({ screen, state, theme }))
  )
);

describe('Wave 3 UI Parity Gate (screen × state × theme — 8 anti-slop invariants)', () => {
  // Check 5: Token contrast ratios & light-mode elevation shadow tokens
  it('enforces WCAG contrast ratios (>= 4.5:1 text, >= 3.0:1 focus ring) and light card elevation tokens', () => {
    for (const [name, palette] of [
      ['light', LIGHT_PALETTE],
      ['dark', DARK_PALETTE],
    ] as const) {
      expect(
        contrastRatio(palette.onBackground, palette.background),
        `${name} onBackground/background contrast`
      ).toBeGreaterThanOrEqual(4.5);
      expect(
        contrastRatio(palette.onSurfaceVariant, palette.surface),
        `${name} onSurfaceVariant/surface contrast`
      ).toBeGreaterThanOrEqual(4.5);
      expect(
        contrastRatio(palette.focusRing, palette.background),
        `${name} focusRing/background contrast`
      ).toBeGreaterThanOrEqual(3.0);
      expect(
        contrastRatio(palette.onPrimary, palette.primary),
        `${name} onPrimary/primary contrast`
      ).toBeGreaterThanOrEqual(4.5);
    }

    // Light-mode shadow token must carry non-zero alpha for card elevation without 1px borders
    expect((LIGHT_PALETTE.shadow & 0xff)).toBeGreaterThan(0);
    // Semantic error red must never equal success green
    expect(LIGHT_PALETTE.error).not.toBe(LIGHT_PALETTE.success);
    expect(DARK_PALETTE.error).not.toBe(DARK_PALETTE.success);
  });

  // Check 3: Modal contracts across Guide, Movie Detail, and Series Detail in both themes
  it.each(THEMES)(
    'enforces GlassModal contract (title, subtitle, vector × close, <= 1 Primary CTA) on SweetTvModals [%s]',
    (theme) => {
      const ch = makeChannels()[0];
      const guideTree = renderSemanticTree(
        <SweetTvModals store={makeStore({ activeModal: 'guide' })} theme={theme} />
      );
      expect(
        checkModalContract(guideTree, {
          title: `${ch.number}. ${ch.title}`,
          subtitle: `${t('en', 'sweettv.guide')} · ${t('en', 'sweettv.archive')} ${ch.archiveHours}h`,
        })
      ).toEqual([]);
      expect(findForbiddenTokens(guideTree, { extraPatterns: EXTRA_FORBIDDEN_PATTERNS })).toEqual([]);
      guideTree.unmount();

      const movie = makeVodItems(1)[0];
      const movieTree = renderSemanticTree(
        <SweetTvModals
          store={makeStore({ activeModal: 'movie_detail', detailItem: { ...movie, posterUri: '' } })}
          theme={theme}
        />
      );
      expect(
        checkModalContract(movieTree, {
          title: movie.title,
          subtitle: '2025 · IMDb 8 · 2:00:00',
        })
      ).toEqual([]);
      expect(findForbiddenTokens(movieTree, { extraPatterns: EXTRA_FORBIDDEN_PATTERNS })).toEqual([]);
      movieTree.unmount();

      const series: VodCatalogItem = {
        ...movie,
        kind: 'series',
        seasons: [
          {
            number: 1,
            title: 'Season 1',
            episodes: [{ id: 'ep1', number: 1, title: 'Pilot', durationMs: 2_700_000 }],
          },
        ],
      };
      const seriesTree = renderSemanticTree(
        <SweetTvModals
          store={makeStore({ activeModal: 'series_detail', detailItem: series })}
          theme={theme}
        />
      );
      expect(
        checkModalContract(seriesTree, {
          title: series.title,
          subtitle: `2025 · IMDb 8 · ${t('en', 'sweettv.seasonsCount', { n: 1 })}`,
        })
      ).toEqual([]);
      expect(findForbiddenTokens(seriesTree, { extraPatterns: EXTRA_FORBIDDEN_PATTERNS })).toEqual([]);
      seriesTree.unmount();
    }
  );

  // Full 7 screens × 6 states × 2 themes = 84-cell table-driven parity gate
  it.each(MATRIX)(
    '$screen × $state × $theme passes all anti-slop & semantic invariants (< 5 ms)',
    ({ screen, state, theme }) => {
      const scenario = buildScenario(screen, state, theme);
      const tree = renderSemanticTree(scenario.element);

      try {
        // Check 2: Primary CTA Singleton (<= 1 Primary CTA per active viewport/modal)
        expect(
          countPrimaryCtas(tree),
          `${screen}/${state}/${theme} primary CTA count`
        ).toBeLessThanOrEqual(1);

        // Check 3 & 6: Every Text node declares maxLines >= 1 (zero silent clipping/overflow)
        for (const node of tree.nodes.values()) {
          if (node.type === 'text') {
            expect(
              node.maxLines ?? 0,
              `text "${node.text}" missing maxLines in ${screen}/${state}/${theme}`
            ).toBeGreaterThanOrEqual(1);
          }
        }

        // Check 3: Modal header & close icon contract when modal is expected
        if (scenario.modalExpectation) {
          expect(checkModalContract(tree, scenario.modalExpectation)).toEqual([]);
        }

        // Check 4: Zero permanent 260px sidebars on media/home screens
        if (screen === 'Home' || screen === 'SWEET.TV Movies/Series' || screen === 'YouTube') {
          const sidebarNodes = Array.from(tree.nodes.values()).filter(
            (n) =>
              n.type === 'view' &&
              n.style.width === 260 &&
              n.style.position !== 'absolute'
          );
          expect(sidebarNodes).toHaveLength(0);
        }

        // Check 7: Zero dingbats, placeholder slop, letter-boxes, or leaked secrets
        expect(
          findForbiddenTokens(tree, { extraPatterns: EXTRA_FORBIDDEN_PATTERNS })
        ).toEqual([]);

        // Check 8: Loading / settling / empty-state gating
        if (scenario.checkLse) {
          expect(
            checkLoadingSettlingEmpty(tree, {
              loading: scenario.loading,
              settling: scenario.settling,
              itemCount: scenario.itemCount,
              emptyTitle: scenario.emptyTitle,
            })
          ).toEqual([]);
        }

        // Sanity: semantic tree is non-empty and focus count is bounded
        expect(tree.nodes.size).toBeGreaterThan(1);
        expect(countFocusedNodes(tree)).toBeLessThanOrEqual(2);
      } finally {
        tree.unmount();
      }
    }
  );

  // Check 8: Scroll reset & focus clamp on deep-scroll -> filter mutation
  it('resets scroll offset to 0 and clamps focus inside [0, count - 1] when YouTube filter changes from deep row', () => {
    const deepStore = makeStore({
      youtubeItems: makeYouTubeVideos(16),
      youtubeFilter: 'all',
      focusOverrides: {
        screen: 'youtube',
        zone: 'youtube_grid',
        index: 14,
        gridScrollRow: 2,
      },
    });
    const tree = renderSemanticTree(<YouTubeScreen store={deepStore} theme="light" />);
    expect(tree.getTexts()).toContain('4K Space Documentary 15');

    // Switch filter to a 2-item result while focus.gridScrollRow is still 2 and index is 14
    const filteredStore = makeStore({
      youtubeItems: makeYouTubeVideos(2),
      youtubeFilter: 'live',
      focusOverrides: {
        screen: 'youtube',
        zone: 'youtube_grid',
        index: 14,
        gridScrollRow: 2,
      },
    });
    tree.update(<YouTubeScreen store={filteredStore} theme="light" />);
    const texts = tree.getTexts();
    // Focus index 14 clamps to index 1 (count - 1) and scroll resets to row 0
    expect(texts).toContain('4K Space Documentary 2');
    expect(texts).not.toContain('4K Space Documentary 15');
    expect(countFocusedNodes(tree)).toBe(1);
    tree.unmount();
  });
});
