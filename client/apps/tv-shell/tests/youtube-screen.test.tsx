import { describe, expect, it } from 'vitest';
import { mountTvApp } from '@tvos/reconciler';
import { CanvasHostBridge } from '@tvos/reconciler/canvas';
import {
  COLORS,
  SAFE_CONTENT_HEIGHT,
  SAFE_CONTENT_WIDTH,
  SAFE_MARGIN_H,
  SAFE_MARGIN_V,
  VIDEO_STREAMS_RAIL_COLLAPSED_WIDTH,
  VIDEO_STREAMS_RAIL_WIDTH,
  getBrandMarkDataUri,
  getIconDataUri,
  getQrSvgDataUri,
  getVideoStreamsGridMetrics,
} from '@tvos/ui-kit';
import type { OnboardingDoc, VodCatalogItem } from '@tvos/protocol';
import { createInitialFocusState, type FocusState } from '../src/focus-engine.js';
import type { TvShellStore } from '../src/hooks/useTvShellStore.js';
import { YouTubeScreen } from '../src/components/YouTubeScreen.js';

const FORBIDDEN_UNICODE_ICON_RE = /[⌂◉◷↺≡▲⌕←✓•▸⚙◈▤◫★▶]/;

function flushReact(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, 15));
}

function assertSafeAreaAndMaxLines(bridge: CanvasHostBridge): void {
  const snap = bridge.getSceneSnapshot();
  for (const node of Object.values(snap.nodes)) {
    if (node.type === 'text') {
      expect(
        node.maxLines ?? 0,
        `text "${node.text}" missing maxLines`
      ).toBeGreaterThanOrEqual(1);
    }
    if (!node.layout.visible || node.id === 0) continue;
    if (
      node.layout.width === 1920 &&
      node.layout.height === 1080 &&
      node.layout.x === 0 &&
      node.layout.y === 0
    ) {
      continue;
    }
    expect(node.layout.x).toBeGreaterThanOrEqual(SAFE_MARGIN_H);
    expect(node.layout.y).toBeGreaterThanOrEqual(SAFE_MARGIN_V);
    expect(node.layout.x + node.layout.width).toBeLessThanOrEqual(
      SAFE_MARGIN_H + SAFE_CONTENT_WIDTH
    );
    expect(node.layout.y + node.layout.height).toBeLessThanOrEqual(
      SAFE_MARGIN_V + SAFE_CONTENT_HEIGHT
    );
  }
}

function getAllTexts(bridge: CanvasHostBridge): string[] {
  return Object.values(bridge.getSceneSnapshot().nodes)
    .filter((n) => n.type === 'text')
    .map((n) => n.text ?? '');
}

function assertZeroUnicodeIconHacks(bridge: CanvasHostBridge): void {
  for (const text of getAllTexts(bridge)) {
    expect(
      FORBIDDEN_UNICODE_ICON_RE.test(text),
      `Forbidden Unicode icon hack found in text: "${text}"`
    ).toBe(false);
  }
}

function getAllImages(bridge: CanvasHostBridge) {
  return Object.values(bridge.getSceneSnapshot().nodes).filter(
    (n) => n.type === 'image'
  );
}

function getMediaImages(bridge: CanvasHostBridge) {
  return getAllImages(bridge).filter(
    (n) => !(n.src ?? '').startsWith('data:image/svg+xml')
  );
}

function getSvgImages(bridge: CanvasHostBridge) {
  return getAllImages(bridge).filter((n) =>
    (n.src ?? '').startsWith('data:image/svg+xml')
  );
}

function makeSampleVideos(count: number): VodCatalogItem[] {
  return Array.from({ length: count }, (_, i) => ({
    id: `yt_vid_${i}`,
    kind: 'youtube_video',
    title: `4K Space Documentary ${i + 1}`,
    channelTitle: `Cosmos Channel ${i + 1}`,
    posterUri: `https://example.invalid/yt_${i}.jpg`,
    durationMs: i === 0 ? undefined : (12 * 60 + i * 15) * 1000,
    isLive: i === 0,
  }));
}

function makeMockStore(overrides: Partial<TvShellStore> = {}): TvShellStore {
  const baseFocus: FocusState = {
    ...createInitialFocusState(),
    screen: 'youtube',
    previousScreen: 'youtube',
    zone: 'youtube_grid',
    index: 0,
    youtubeSection: 'recommendations',
    youtubeRailIndex: 0,
    gridScrollRow: 0,
  };

  return {
    locale: 'en',
    selectedLanguageId: 'en',
    system: {
      lang: 'en',
      audioOut: 'hdmi',
      cecState: 'on',
      qualityCap: '1080p',
      favourites: [],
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
    channels: [],
    epgByChannel: {},
    allPrograms: [],
    quickResume: [],
    focus: baseFocus,
    activeModal: null,
    timeline: {} as TvShellStore['timeline'],
    miniPlayerActive: false,
    toast: null,
    clockNowMs: Date.now(),

    sweettvFilter: 'all',
    sweettvPendingFilter: null,
    sweettvSort: 'popular',
    sweettvQuery: '',
    sweettvChips: [],
    sweettvItems: [],
    sweettvChannelsFiltered: [],
    sweettvTotal: 0,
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
    youtubeChips: [
      { id: 'all', label: 'All' },
      { id: 'video', label: 'Video' },
      { id: 'live', label: 'Live' },
    ],
    youtubeItems: makeSampleVideos(8),
    youtubeTotal: 8,
    youtubeLoading: false,
    youtubeSettling: false,
    youtubeError: false,
    youtubeStateCard: 'none',

    searchInputTarget: 'youtube',
    searchDraft: '',

    dispatchKey: () => {},
    openApp: () => {},
    setLocale: () => {},
    ...overrides,
  };
}

describe('YouTubeScreen (Wave 2 Option A on @tvos/ui-kit)', () => {
  it('renders <=80px vector-icon collapsed rail with BrandMark and expands as 260px floating overlay on rail focus (0 Unicode hacks)', async () => {
    const bridge = new CanvasHostBridge();
    const gridStore = makeMockStore();

    const mounted = mountTvApp(<YouTubeScreen store={gridStore} />, bridge);
    await flushReact();
    assertSafeAreaAndMaxLines(bridge);
    assertZeroUnicodeIconHacks(bridge);

    let snap = bridge.getSceneSnapshot();
    const collapsedRail = Object.values(snap.nodes).find(
      (n) =>
        n.type === 'view' &&
        n.layout.width === VIDEO_STREAMS_RAIL_COLLAPSED_WIDTH
    );
    expect(collapsedRail).toBeDefined();
    expect(collapsedRail?.layout.width).toBeLessThanOrEqual(80);

    // BrandMark('video-stream') + vector icons are mounted as SVG data URIs
    const svgSrcs = getSvgImages(bridge).map((img) => img.src);
    expect(svgSrcs).toContain(getBrandMarkDataUri('video-stream', 36));
    expect(svgSrcs).toContain(getIconDataUri('home', COLORS.white, 24));
    expect(svgSrcs).toContain(getIconDataUri('subscriptions', COLORS.textMuted, 24));
    expect(svgSrcs).toContain(getIconDataUri('watchLater', COLORS.textMuted, 24));
    expect(svgSrcs).toContain(getIconDataUri('history', COLORS.textMuted, 24));
    expect(svgSrcs).toContain(getIconDataUri('playlists', COLORS.textMuted, 24));
    expect(svgSrcs).toContain(getIconDataUri('trending', COLORS.textMuted, 24));
    expect(svgSrcs).toContain(getIconDataUri('search', COLORS.textMuted, 24));

    let texts = getAllTexts(bridge);
    expect(texts).not.toContain('Subscriptions');
    expect(texts).not.toContain('Watch later');
    expect(texts).not.toContain('YT');

    // Focus moves to rail -> 260px floating overlay expands WITHOUT shifting the 4-col grid
    const railStore = makeMockStore({
      focus: {
        ...gridStore.focus,
        zone: 'youtube_rail',
        index: 1,
      },
    });
    mounted.update(<YouTubeScreen store={railStore} />);
    await flushReact();
    assertSafeAreaAndMaxLines(bridge);
    assertZeroUnicodeIconHacks(bridge);

    snap = bridge.getSceneSnapshot();
    const expandedOverlayRail = Object.values(snap.nodes).find(
      (n) =>
        n.type === 'view' &&
        n.layout.width === VIDEO_STREAMS_RAIL_WIDTH &&
        n.style.position === 'absolute'
    );
    expect(expandedOverlayRail).toBeDefined();
    expect(expandedOverlayRail?.layout.width).toBe(260);

    // Grid thumbnail geometry stays fixed at collapsed 4-col dimensions (395x222)
    const mediaImgs = getMediaImages(bridge);
    expect(mediaImgs).toHaveLength(8);
    expect(mediaImgs[0]?.layout.width).toBe(395);
    expect(mediaImgs[0]?.layout.height).toBe(222);

    texts = getAllTexts(bridge);
    expect(texts).toContain('Subscriptions');
    expect(texts).toContain('Watch later');

    mounted.unmount();
    bridge.destroy();
  });

  it('renders borderless 16:9 VideoCards on #0B0D11 canvas with #FFFFFF focus halo and vector fallback when thumbnail is absent', async () => {
    const bridge = new CanvasHostBridge();
    const itemsWithMissingThumb = makeSampleVideos(8).map((item, idx) =>
      idx === 1 ? { ...item, posterUri: '' } : item
    );
    const store = makeMockStore({
      youtubeItems: itemsWithMissingThumb,
      youtubeQuery: 'space',
      youtubeNavStack: [{ key: 'pl_1', title: 'Space Mix' }],
    });

    const mounted = mountTvApp(<YouTubeScreen store={store} />, bridge);
    await flushReact();
    assertSafeAreaAndMaxLines(bridge);
    assertZeroUnicodeIconHacks(bridge);

    const metrics = getVideoStreamsGridMetrics(false, true);
    expect(metrics.cols).toBe(4);
    expect(metrics.thumbWidth).toBe(395);
    expect(metrics.thumbHeight).toBe(222);
    expect(metrics.thumbWidth / metrics.thumbHeight).toBeCloseTo(16 / 9, 1);

    // 7 items have network thumbnails; item 1 uses vector 'play' Icon fallback (zero letter-box initials)
    const mediaImages = getMediaImages(bridge);
    expect(mediaImages).toHaveLength(7);
    for (const img of mediaImages) {
      expect(img.layout.width).toBe(metrics.thumbWidth);
      expect(img.layout.height).toBe(metrics.thumbHeight);
    }
    const svgSrcs = getSvgImages(bridge).map((img) => img.src);
    expect(svgSrcs).toContain(getIconDataUri('play', COLORS.textMuted, 28));
    expect(svgSrcs).toContain(getIconDataUri('back', COLORS.textPrimary, 18));

    const texts = getAllTexts(bridge);
    expect(texts).toContain('4K Space Documentary 1');
    expect(texts).toContain('Cosmos Channel 1');
    expect(texts).toContain('Live');
    expect(texts).toContain('Search: space');
    expect(texts).toContain('Alex');
    expect(texts).toContain('Space Mix');

    // Only the single focused VideoCard FocusFrame should carry a #FFFFFF focus halo
    const borderedNodes = Object.values(bridge.getSceneSnapshot().nodes).filter(
      (n) => n.type === 'view' && (n.style.borderWidth ?? 0) > 0
    );
    expect(borderedNodes).toHaveLength(1);
    expect(borderedNodes[0]?.style.borderColor).toBe(COLORS.focusRing);

    mounted.unmount();
    bridge.destroy();
  });

  it('renders borderless API Key Wizard with real scannable QrCode, vector step Icons, action-verb Button, and secret redaction', async () => {
    const bridge = new CanvasHostBridge();
    const expectedPhoneUrl = 'http://192.168.2.2:8080';
    const expectedQrUri = getQrSvgDataUri(expectedPhoneUrl, 192, '#0B0D11', '#FFFFFF');

    // Case 1: default need_key state before onboarding doc arrives
    const initialStore = makeMockStore({
      focus: {
        ...createInitialFocusState(),
        screen: 'youtube',
        previousScreen: 'youtube',
        zone: 'youtube_empty',
        index: 0,
      },
      system: {
        ...makeMockStore().system,
        ytKeysConfigured: false,
      },
      youtubeItems: [],
      youtubeStateCard: 'need_key',
    });

    const mounted = mountTvApp(<YouTubeScreen store={initialStore} />, bridge);
    await flushReact();
    assertSafeAreaAndMaxLines(bridge);
    assertZeroUnicodeIconHacks(bridge);

    let texts = getAllTexts(bridge);
    expect(texts).toContain('Google API key needed');
    expect(texts).toContain('YouTube Key Wizard');
    expect(texts).toContain(expectedPhoneUrl);
    expect(texts).toContain('Secrets stay on device');

    // Real scannable QR code SVG is rendered
    expect(getSvgImages(bridge).map((img) => img.src)).toContain(expectedQrUri);
    expect(getMediaImages(bridge)).toHaveLength(0);

    // Only the focused CTA Button FocusFrame has a border (zero nested borders)
    let borderedNodes = Object.values(bridge.getSceneSnapshot().nodes).filter(
      (n) => n.type === 'view' && (n.style.borderWidth ?? 0) > 0
    );
    expect(borderedNodes).toHaveLength(1);
    expect(borderedNodes[0]?.style.borderColor).toBe(COLORS.focusRing);

    // Case 2: active YouTube keys onboarding doc with step progress & secret pattern
    const keysDoc: OnboardingDoc = {
      v: 1,
      service: 'youtube',
      flow: 'keys',
      state: 'active',
      kicker: { tv: 'YouTube Setup', phone: 'Setup' },
      title: { tv: '4-step Key Setup', phone: 'Keys' },
      step: 1,
      steps: [
        { id: 's1', tv: 'Create Google Cloud project', phone: 'Create project' },
        { id: 's2', tv: 'Enable YouTube Data API', phone: 'Enable API' },
        { id: 's3', tv: 'Paste API key on phone', phone: 'Paste key' },
      ],
      items: [
        { id: 'api_key', label: 'API Key', s: 'ok' },
        { id: 'oauth_id', label: 'Client ID', s: 'wait' },
      ],
      hint: { tv: 'Leaked AIzaSySecretKey999999999999', phone: 'Safe' },
      expiresMs: Date.now() + 60_000,
    };

    const withDocStore = makeMockStore({
      ...initialStore,
      onboardingDocs: [keysDoc],
      activeOnboardingDoc: keysDoc,
    });
    mounted.update(<YouTubeScreen store={withDocStore} />);
    await flushReact();
    assertSafeAreaAndMaxLines(bridge);
    assertZeroUnicodeIconHacks(bridge);

    texts = getAllTexts(bridge);
    expect(texts).toContain('YouTube Setup');
    expect(texts).toContain('Google API key needed');
    expect(texts).toContain('4-step Key Setup');
    expect(texts).toContain('1. Create Google Cloud project');
    expect(texts).toContain('2. Enable YouTube Data API');
    expect(texts).toContain('3. Paste API key on phone');
    expect(texts).toContain('Done');
    expect(texts).toContain('Current');
    expect(texts).toContain('Todo');
    expect(texts).toContain('API Key');
    expect(texts).toContain('Client ID');
    expect(texts.some((line) => line.includes('AIzaSySecretKey999999999999'))).toBe(false);
    expect(texts.some((line) => line.includes('[REDACTED]'))).toBe(true);

    // Vector step & checklist Icons + real QrCode SVG are mounted
    const docSvgSrcs = getSvgImages(bridge).map((img) => img.src);
    expect(docSvgSrcs).toContain(expectedQrUri);
    expect(docSvgSrcs).toContain(getIconDataUri('check', COLORS.green, 20));
    expect(docSvgSrcs).toContain(getIconDataUri('play', COLORS.accentIce, 20));
    expect(docSvgSrcs).toContain(getIconDataUri('clock', COLORS.textMuted, 20));

    // Strictly 1 bordered node (the focused CTA Button halo), 0 media images
    borderedNodes = Object.values(bridge.getSceneSnapshot().nodes).filter(
      (n) => n.type === 'view' && (n.style.borderWidth ?? 0) > 0
    );
    expect(borderedNodes).toHaveLength(1);
    expect(getMediaImages(bridge)).toHaveLength(0);

    mounted.unmount();
    bridge.destroy();
  });

  it('renders SkeletonGrid with 0 media <Image> mounts during settling and borderless EmptyState only when !loading && !settling && items.length === 0', async () => {
    const bridge = new CanvasHostBridge();
    const settlingStore = makeMockStore({
      youtubeSettling: true,
      youtubeItems: makeSampleVideos(8),
    });

    const mounted = mountTvApp(<YouTubeScreen store={settlingStore} />, bridge);
    await flushReact();
    assertSafeAreaAndMaxLines(bridge);
    assertZeroUnicodeIconHacks(bridge);

    // Strictly 0 network/media <Image> nodes during settling
    expect(getMediaImages(bridge)).toHaveLength(0);
    const settlingTexts = getAllTexts(bridge);
    expect(settlingTexts).toContain('Loading…');
    expect(settlingTexts).not.toContain('4K Space Documentary 1');
    expect(settlingTexts).not.toContain('Nothing here yet');

    // After settle completes -> all 8 VideoCard media <Image> nodes mount
    mounted.update(
      <YouTubeScreen
        store={makeMockStore({
          youtubeSettling: false,
          youtubeItems: makeSampleVideos(8),
        })}
      />
    );
    await flushReact();
    assertSafeAreaAndMaxLines(bridge);
    expect(getMediaImages(bridge)).toHaveLength(8);

    // When !loading && !settling && items.length === 0 -> borderless EmptyState renders
    mounted.update(
      <YouTubeScreen
        store={makeMockStore({
          focus: {
            ...createInitialFocusState(),
            screen: 'youtube',
            previousScreen: 'youtube',
            zone: 'youtube_empty',
            index: 0,
          },
          youtubeLoading: false,
          youtubeSettling: false,
          youtubeItems: [],
          youtubeStateCard: 'none',
        })}
      />
    );
    await flushReact();
    assertSafeAreaAndMaxLines(bridge);
    assertZeroUnicodeIconHacks(bridge);

    expect(getMediaImages(bridge)).toHaveLength(0);
    const emptyTexts = getAllTexts(bridge);
    expect(emptyTexts).toContain('Nothing here yet');
    expect(emptyTexts).toContain('Retry');

    mounted.unmount();
    bridge.destroy();
  });
});
