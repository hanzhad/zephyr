import { describe, expect, it } from 'vitest';
import { mountTvApp } from '@tvos/reconciler';
import { CanvasHostBridge } from '@tvos/reconciler/canvas';
import { t, type ChannelSummary, type EpgProgram, type VodCatalogItem } from '@tvos/protocol';
import {
  COLORS,
  RAIL_COLLAPSED_WIDTH,
  RAIL_EXPANDED_WIDTH,
  getVodCinemaGridMetrics,
} from '@tvos/ui-kit';
import { createInitialFocusState, type FocusState, type SweetTvSectionId } from '../src/focus-engine.js';
import type { TvShellStore } from '../src/hooks/useTvShellStore.js';
import { SweetTvScreen } from '../src/components/SweetTvScreen.js';
import { SweetTvModals } from '../src/components/SweetTvModals.js';
import {
  buildGuideDayTabs,
  classifyGuideProgram,
  normalizeSweetTvChips,
} from '../src/utils/channels.js';

function flushReact(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, 15));
}

const FORBIDDEN_UNICODE_ICONS = /[⌕▶★◈▤◫‹›▸⚙⌂◉◷↺≡▲▼]/;
const BASE_NOW_MS = new Date(2026, 11, 18, 20, 30, 0, 0).getTime();

function makeChannels(): ChannelSummary[] {
  return [
    {
      id: 'ch1',
      number: 1,
      title: '1+1 HD',
      logoUri: 'https://example.invalid/logo-ch1.png',
      categories: ['main'],
      archiveHours: 168,
      favourite: false,
    },
    {
      id: 'ch2',
      number: 2,
      title: 'ICTV HD',
      logoUri: 'https://example.invalid/logo-ch2.png',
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
        title: 'Дневной выпуск',
        startMs: BASE_NOW_MS - 90 * 60_000,
        endMs: BASE_NOW_MS - 30 * 60_000,
        canArchive: true,
      },
      {
        id: 'p_live',
        channelId: 'ch1',
        title: 'Вечерние новости',
        startMs: BASE_NOW_MS - 30 * 60_000,
        endMs: BASE_NOW_MS + 30 * 60_000,
        posterUri: 'https://example.invalid/live-hero.jpg',
        canArchive: true,
      },
      {
        id: 'p_next',
        channelId: 'ch1',
        title: 'Ночной фильм',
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
    title: `Фильм ${i + 1}`,
    subtitle: 'Фантастика · 2025',
    description: `Описание фильма ${i + 1}`,
    posterUri: `https://example.invalid/poster-${i + 1}.jpg`,
    bannerUri: `https://example.invalid/banner-${i + 1}.jpg`,
    year: 2025,
    imdb: Number(`8.${i}`),
    durationMs: 120 * 60_000,
    favourite: i === 0,
  }));
}

function createMockStore(
  overrides: Partial<TvShellStore> & { focusOverrides?: Partial<FocusState> } = {}
): TvShellStore {
  const { focusOverrides, ...rest } = overrides;
  const focus: FocusState = {
    ...createInitialFocusState(),
    screen: 'sweettv',
    zone: 'sweettv_grid',
    index: 0,
    sweettvSection: 'movies',
    sweettvRailIndex: 5,
    ...focusOverrides,
  };

  return {
    locale: 'ru',
    selectedLanguageId: 'ru',
    system: {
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
    },
    cast: { owner: 'shell', sinceMs: 0 },
    onboardingDocs: [],
    activeOnboardingDoc: null,
    channels: makeChannels(),
    epgByChannel: makeEpg(),
    allPrograms: Object.values(makeEpg()).flat(),
    quickResume: [],
    focus,
    activeModal: null,
    timeline: {} as TvShellStore['timeline'],
    miniPlayerActive: false,
    toast: null,
    clockNowMs: BASE_NOW_MS,
    sweettvFilter: 'all',
    sweettvPendingFilter: null,
    sweettvSort: 'popular',
    sweettvQuery: '',
    sweettvChips: [
      { id: 'all', label: 'Все' },
      { id: 'drama', label: 'Драма' },
      { id: 'scifi', label: 'Фантастика' },
    ],
    sweettvItems: makeVodItems(7),
    sweettvChannelsFiltered: makeChannels(),
    sweettvTotal: 7,
    sweettvLoading: false,
    sweettvSettling: false,
    sweettvLivePreviewChannelId: null,
    guideChannel: null,
    guideDay: 'today',
    guideDayOffset: 0,
    guideDayTabs: [],
    guideRows: [],
    guideReturnContext: null,
    epgLoading: false,
    detailItem: null,
    detailSeasonIndex: 0,
    vodDetailLoading: false,
    youtubeFilter: 'all',
    youtubePendingFilter: null,
    youtubeQuery: '',
    youtubeNavStack: [],
    youtubeChips: [],
    youtubeItems: [],
    youtubeTotal: 0,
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

function collectTexts(bridge: CanvasHostBridge): string[] {
  const snap = bridge.getSceneSnapshot();
  return Object.values(snap.nodes)
    .filter((n) => n.type === 'text')
    .map((n) => n.text ?? '');
}

function collectImageSources(bridge: CanvasHostBridge): string[] {
  const snap = bridge.getSceneSnapshot();
  return Object.values(snap.nodes)
    .filter((n) => n.type === 'image')
    .map((n) => n.src ?? '');
}

function countMediaImages(bridge: CanvasHostBridge): number {
  return collectImageSources(bridge).filter(
    (src) => !src.startsWith('data:image/svg+xml')
  ).length;
}

describe('SweetTvScreen (Wave 2 Hybrid A+C)', () => {
  it('collapses rail to <=80px vector icons, floats 260px overlay on focus without pushing 5-col grid, and has 0 Unicode/letter-box hacks', async () => {
    const bridge = new CanvasHostBridge();
    const expectedMetrics = getVodCinemaGridMetrics(false, true);
    const gridStore = createMockStore({
      focusOverrides: { zone: 'sweettv_grid', sweettvSection: 'movies', index: 0 },
    });

    const mounted = mountTvApp(<SweetTvScreen store={gridStore} />, bridge);
    await flushReact();

    let snap = bridge.getSceneSnapshot();
    const collapsedRail = Object.values(snap.nodes).find(
      (n) => n.type === 'view' && n.layout.width === RAIL_COLLAPSED_WIDTH
    );
    expect(collapsedRail).toBeDefined();

    // Vector SVG icons & BrandMark mounted, zero Unicode hacks or SW/TV letter-boxes
    let texts = collectTexts(bridge);
    for (const txt of texts) {
      expect(FORBIDDEN_UNICODE_ICONS.test(txt), `forbidden Unicode glyph in "${txt}"`).toBe(false);
    }
    expect(texts).not.toContain('SW');
    expect(texts).not.toContain('TV');
    expect(texts).not.toContain('ФИ');
    expect(texts).not.toContain('CE');
    expect(
      collectImageSources(bridge).some((src) => src.startsWith('data:image/svg+xml'))
    ).toBe(true);

    // Expanded floating overlay when focus moves to rail — 5-col grid remains unpushed
    const railStore = createMockStore({
      focusOverrides: { zone: 'sweettv_rail', sweettvSection: 'movies', index: 5 },
    });
    mounted.update(<SweetTvScreen store={railStore} />);
    await flushReact();

    snap = bridge.getSceneSnapshot();
    const expandedRail = Object.values(snap.nodes).find(
      (n) => n.type === 'view' && n.layout.width === RAIL_EXPANDED_WIDTH
    );
    expect(expandedRail).toBeDefined();
    expect(expandedRail?.style?.position).toBe('absolute');

    const posterCardsDuringOverlay = Object.values(snap.nodes).filter(
      (n) => n.type === 'view' && n.layout.width === expectedMetrics.cardWidth
    );
    expect(posterCardsDuringOverlay.length).toBe(5);

    texts = collectTexts(bridge);
    expect(texts).toContain(t('ru', 'sweettv.sectionMovies'));
    expect(texts).toContain(t('ru', 'sweettv.sectionSeries'));
    expect(texts).toContain(t('ru', 'sweettv.sectionChannels'));
    for (const txt of texts) {
      expect(FORBIDDEN_UNICODE_ICONS.test(txt), `forbidden Unicode glyph in "${txt}"`).toBe(false);
    }

    mounted.unmount();
    bridge.destroy();
  });

  it('renders 5-column borderless 2:3 PosterCards on #0B0D11 with direct hero quick-actions and normalized Series/Shows chips', async () => {
    const bridge = new CanvasHostBridge();
    const expectedMetrics = getVodCinemaGridMetrics(false, true);
    expect(expectedMetrics.cols).toBe(5);

    const seriesStore = createMockStore({
      focusOverrides: { zone: 'sweettv_grid', sweettvSection: 'series', index: 0 },
      sweettvChips: [
        { id: 'all', label: 'Все фильмы' },
        { id: 'drama', label: 'Драма' },
      ],
      sweettvItems: makeVodItems(7),
    });

    const mounted = mountTvApp(<SweetTvScreen store={seriesStore} />, bridge);
    await flushReact();

    const snap = bridge.getSceneSnapshot();
    const posterCardFrames = Object.values(snap.nodes).filter(
      (n) => n.type === 'view' && n.layout.width === expectedMetrics.cardWidth
    );
    expect(posterCardFrames.length).toBe(5);

    // Zero grey coffin wrappers around borderless poster cards
    const coffinWrappers = Object.values(snap.nodes).filter(
      (n) =>
        n.type === 'view' &&
        n.layout.width === expectedMetrics.innerCardWidth &&
        n.layout.height === expectedMetrics.innerCardHeight &&
        n.style?.backgroundColor === COLORS.surface
    );
    expect(coffinWrappers.length).toBe(0);

    const texts = collectTexts(bridge);
    expect(texts).toContain('Все сериалы');
    expect(texts).not.toContain('Все фильмы');

    // Direct hero quick-actions (Watch / From start / Favourites)
    expect(texts).toContain(t('ru', 'common.watch'));
    expect(texts).toContain(t('ru', 'player.fromStart'));
    expect(texts).toContain(t('ru', 'sweettv.inFavourites'));

    // Zero filler copy
    expect(texts.some((txt) => txt.includes(t('ru', 'sweettv.guideHelp')))).toBe(false);

    // Verify Shows normalization too
    const showsChips = normalizeSweetTvChips('shows', 'ru', [
      { id: '0', label: 'Все фильмы' },
      { id: 'reality', label: 'Реалити' },
    ]);
    expect(showsChips[0].label).toBe('Все шоу');

    // Verify Continue / Favourites / Search also use VodCinemaTemplate (5-col borderless)
    for (const sec of ['continue', 'favourites', 'search'] as SweetTvSectionId[]) {
      const secStore = createMockStore({
        focusOverrides: { zone: 'sweettv_grid', sweettvSection: sec, index: 0 },
        sweettvItems: makeVodItems(6),
      });
      mounted.update(<SweetTvScreen store={secStore} />);
      await flushReact();
      const s = bridge.getSceneSnapshot();
      const cards = Object.values(s.nodes).filter(
        (n) => n.type === 'view' && n.layout.width === expectedMetrics.cardWidth
      );
      expect(cards.length, `section ${sec} should render 5 VOD poster cards`).toBe(5);
    }

    mounted.unmount();
    bridge.destroy();
  });

  it('purges tautology badges, filler copy, and wrong CTA in empty filtered Series', async () => {
    const bridge = new CanvasHostBridge();
    const emptySeriesStore = createMockStore({
      focusOverrides: { zone: 'sweettv_empty', sweettvSection: 'series', index: 0 },
      sweettvFilter: 'drama',
      sweettvItems: [],
    });

    const mounted = mountTvApp(<SweetTvScreen store={emptySeriesStore} />, bridge);
    await flushReact();

    const texts = collectTexts(bridge);
    // Must not repeat section title in both badge and hero title
    expect(texts.filter((txt) => txt === t('ru', 'sweettv.sectionSeries')).length).toBeLessThanOrEqual(1);
    // Must not show "Все каналы" inside Series
    expect(texts).not.toContain(t('ru', 'sweettv.allChannels'));
    // Must show context-accurate reset filter CTA
    expect(texts).toContain('Сбросить фильтр');
    // Must not show captain-obvious filler copy
    expect(texts.some((txt) => txt.includes('OK играет'))).toBe(false);

    mounted.unmount();
    bridge.destroy();
  });

  it('renders TvArchiveTemplate in split mode for channels on #0E1117 with #A8C7FA active pill and hero quick-actions', async () => {
    const bridge = new CanvasHostBridge();
    const channels = makeChannels();
    const channelItems: VodCatalogItem[] = channels.map((ch) => ({
      id: ch.id,
      kind: 'show_tv',
      title: ch.title,
      posterUri: ch.logoUri,
      favourite: ch.favourite,
    }));

    const store = createMockStore({
      focusOverrides: { zone: 'sweettv_grid', sweettvSection: 'channels', index: 0 },
      channels,
      sweettvItems: channelItems,
      sweettvFilter: 'main',
      sweettvChips: [{ id: 'main', label: 'Основные' }],
    });

    const mounted = mountTvApp(<SweetTvScreen store={store} />, bridge);
    await flushReact();

    const snap = bridge.getSceneSnapshot();
    // Root canvas uses #0E1117 (COLORS.canvasAlt)
    const rootCanvas = Object.values(snap.nodes).find(
      (n) => n.type === 'view' && n.style?.backgroundColor === COLORS.canvasAlt
    );
    expect(rootCanvas).toBeDefined();

    // Active channel row uses #A8C7FA (COLORS.accentIce) pill
    const activePill = Object.values(snap.nodes).find(
      (n) => n.type === 'view' && n.style?.backgroundColor === COLORS.accentIce
    );
    expect(activePill).toBeDefined();

    const texts = collectTexts(bridge);
    // Left compact channel list
    expect(texts.some((txt) => txt.includes('1. 1+1 HD'))).toBe(true);
    expect(texts.some((txt) => txt.includes('2. ICTV HD'))).toBe(true);
    expect(texts).toContain('168h');
    // Right EPG schedule rows with archive / live / upcoming markers
    expect(texts).toContain('Дневной выпуск');
    expect(texts).toContain('Вечерние новости');
    expect(texts).toContain('Ночной фильм');
    expect(texts).toContain(t('ru', 'sweettv.archive'));
    expect(texts).toContain(t('ru', 'common.live'));
    // Direct hero quick-actions
    expect(texts).toContain(t('ru', 'common.watch'));
    expect(texts).toContain(t('ru', 'player.fromStart'));
    expect(texts).toContain(t('ru', 'sweettv.guide'));
    // Zero Unicode hacks
    for (const txt of texts) {
      expect(FORBIDDEN_UNICODE_ICONS.test(txt), `forbidden Unicode glyph in "${txt}"`).toBe(false);
    }

    mounted.unmount();
    bridge.destroy();
  });

  it('renders SkeletonHero/SkeletonGrid with 0 media <Image> mounts during settling in both VOD and Channels views', async () => {
    const bridge = new CanvasHostBridge();

    // 1. VOD settling
    const vodSettlingStore = createMockStore({
      focusOverrides: { zone: 'sweettv_grid', sweettvSection: 'movies', index: 0 },
      sweettvSettling: true,
      sweettvItems: makeVodItems(5),
    });
    const mounted = mountTvApp(<SweetTvScreen store={vodSettlingStore} />, bridge);
    await flushReact();
    expect(countMediaImages(bridge)).toBe(0);

    // 2. Channels split settling
    const channels = makeChannels();
    const chSettlingStore = createMockStore({
      focusOverrides: { zone: 'sweettv_grid', sweettvSection: 'channels', index: 0 },
      sweettvSettling: true,
      channels,
      sweettvItems: channels.map((ch) => ({
        id: ch.id,
        kind: 'show_tv',
        title: ch.title,
        posterUri: ch.logoUri,
      })),
    });
    mounted.update(<SweetTvScreen store={chSettlingStore} />);
    await flushReact();
    expect(countMediaImages(bridge)).toBe(0);

    mounted.unmount();
    bridge.destroy();
  });
});

describe('SweetTvModals (Wave 2 Hybrid A+C borderless tokens)', () => {
  it('renders guide, movie_detail, and series_detail modals on Wave 1 ModalFrame/Button/Icon with zero nested borders, zero filler, and zero Unicode hacks', async () => {
    const bridge = new CanvasHostBridge();
    const ch = makeChannels()[0];
    const progs = makeEpg().ch1;
    const guideRows = progs.map((p) => classifyGuideProgram(p, ch, BASE_NOW_MS));

    // 1. Guide modal (with enough day tabs to trigger left/right vector chevrons)
    const guideStore = createMockStore({
      activeModal: 'guide',
      guideChannel: ch,
      guideDayOffset: 0,
      guideDayTabs: buildGuideDayTabs(ch, 'ru', BASE_NOW_MS),
      guideRows,
      focusOverrides: { modalZone: 'list', modalIndex: 1 },
    });

    const mounted = mountTvApp(<SweetTvModals store={guideStore} />, bridge);
    await flushReact();

    let snap = bridge.getSceneSnapshot();
    let borderedViews = Object.values(snap.nodes).filter(
      (n) => n.type === 'view' && (n.style?.borderWidth ?? 0) > 0
    );
    expect(borderedViews.length).toBe(1);
    expect(borderedViews[0].style?.borderColor).toBe(COLORS.focusRing);

    let texts = collectTexts(bridge);
    expect(texts.some((txt) => txt.includes(t('ru', 'sweettv.guideHelp')))).toBe(false);
    for (const txt of texts) {
      expect(FORBIDDEN_UNICODE_ICONS.test(txt), `forbidden Unicode glyph in guide "${txt}"`).toBe(false);
    }

    // 2. Movie Detail modal (including missing posterUri -> vector Icon fallback, no letter-box)
    const movieStore = createMockStore({
      activeModal: 'movie_detail',
      detailItem: { ...makeVodItems(1)[0], posterUri: '' },
      focusOverrides: { modalZone: 'actions', modalIndex: 0 },
    });
    mounted.update(<SweetTvModals store={movieStore} />);
    await flushReact();

    snap = bridge.getSceneSnapshot();
    borderedViews = Object.values(snap.nodes).filter(
      (n) => n.type === 'view' && (n.style?.borderWidth ?? 0) > 0
    );
    expect(borderedViews.length).toBe(1);
    expect(borderedViews[0].style?.borderColor).toBe(COLORS.focusRing);
    texts = collectTexts(bridge);
    expect(texts).not.toContain('ФИ');
    for (const txt of texts) {
      expect(FORBIDDEN_UNICODE_ICONS.test(txt), `forbidden Unicode glyph in movie "${txt}"`).toBe(false);
    }

    // 3. Series Detail modal
    const seriesItem: VodCatalogItem = {
      ...makeVodItems(1)[0],
      kind: 'series',
      seasons: [
        {
          number: 1,
          title: 'Сезон 1',
          episodes: [
            { id: 'ep1', number: 1, title: 'Пилот', durationMs: 45 * 60_000 },
            { id: 'ep2', number: 2, title: 'Продолжение', durationMs: 48 * 60_000 },
          ],
        },
      ],
    };
    const seriesStore = createMockStore({
      activeModal: 'series_detail',
      detailItem: seriesItem,
      detailSeasonIndex: 0,
      focusOverrides: { modalZone: 'actions', modalIndex: 0 },
    });
    mounted.update(<SweetTvModals store={seriesStore} />);
    await flushReact();

    snap = bridge.getSceneSnapshot();
    borderedViews = Object.values(snap.nodes).filter(
      (n) => n.type === 'view' && (n.style?.borderWidth ?? 0) > 0
    );
    expect(borderedViews.length).toBe(1);
    expect(borderedViews[0].style?.borderColor).toBe(COLORS.focusRing);

    texts = collectTexts(bridge);
    for (const txt of texts) {
      expect(FORBIDDEN_UNICODE_ICONS.test(txt), `forbidden Unicode glyph in series "${txt}"`).toBe(false);
    }

    for (const node of Object.values(snap.nodes)) {
      if (node.type === 'text') {
        expect(node.maxLines ?? 0).toBeGreaterThanOrEqual(1);
      }
    }

    mounted.unmount();
    bridge.destroy();
  });
});
