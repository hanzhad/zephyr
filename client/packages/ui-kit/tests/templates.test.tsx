import { describe, expect, it } from 'vitest';
import { Text, View, mountTvApp } from '@tvos/reconciler';
import { CanvasHostBridge } from '@tvos/reconciler/canvas';
import {
  SAFE_CONTENT_HEIGHT,
  SAFE_CONTENT_WIDTH,
  SAFE_MARGIN_H,
  SAFE_MARGIN_V,
  TvArchiveTemplate,
  VideoStreamsTemplate,
  VodCinemaTemplate,
  getTvArchiveGridMetrics,
  getVideoStreamsGridMetrics,
  getVodCinemaGridMetrics,
} from '@tvos/ui-kit';

function flushReact(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, 15));
}

function assertSafeAreaAndMaxLines(bridge: CanvasHostBridge): void {
  const snap = bridge.getSceneSnapshot();
  for (const node of Object.values(snap.nodes)) {
    if (node.type === 'text') {
      expect(node.maxLines ?? 0, `text "${node.text}" missing maxLines`).toBeGreaterThanOrEqual(1);
    }
    if (!node.layout.visible || node.id === 0) continue;
    // Skip root 1920x1080 container
    if (node.layout.width === 1920 && node.layout.height === 1080 && node.layout.x === 0 && node.layout.y === 0) {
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

const RAIL_ITEMS = [
  { id: 'sec1', label: 'Channels' },
  { id: 'sec2', label: 'Movies' },
  { id: 'sec3', label: 'Series' },
];

const CHIPS = [
  { id: 'all', label: 'All' },
  { id: 'news', label: 'News' },
  { id: 'sport', label: 'Sport' },
];

describe('@tvos/ui-kit templates', () => {
  it('renders TvArchiveTemplate within safe area and avoids MiniPlayer overlap at x=1376', async () => {
    const items = Array.from({ length: 6 }, (_, i) => ({
      id: `ch_${i}`,
      channelNumber: i + 1,
      title: `Channel ${i + 1}`,
      programTitle: `Evening Show ${i + 1}`,
      timeRange: '19:00–20:00',
      progressFraction: 0.45,
      archiveHours: 72,
      guideHint: 'Guide',
    }));

    const bridge = new CanvasHostBridge();
    const mounted = mountTvApp(
      <TvArchiveTemplate
        railTitle="TV"
        railItems={RAIL_ITEMS}
        activeRailId="sec1"
        focusedRailIndex={null}
        headerActions={[
          { id: 'search', label: 'Search' },
          { id: 'sort', label: 'Popular' },
        ]}
        guideAction={{ id: 'guide', label: 'Programme guide' }}
        focusedHeaderIndex={2}
        countText="6 channels"
        hero={{
          title: 'Evening Show 1',
          subtitle: 'Channel 1 · 19:00–20:00',
          badgeText: 'Live',
          badgeActive: true,
          archiveLabel: 'Archive · 72h',
        }}
        chips={CHIPS}
        activeChipId="all"
        items={items}
        focusedItemIndex={0}
        miniPlayerActive={false}
      />,
      bridge
    );

    await flushReact();
    assertSafeAreaAndMaxLines(bridge);

    // Enable MiniPlayer -> cols switches from 3 to 2 and stays left of x=1376
    mounted.update(
      <TvArchiveTemplate
        railTitle="TV"
        railItems={RAIL_ITEMS}
        activeRailId="sec1"
        headerActions={[{ id: 'search', label: 'Search' }]}
        guideAction={{ id: 'guide', label: 'Programme guide' }}
        hero={{ title: 'Evening Show 1', badgeText: 'PiP active' }}
        chips={CHIPS}
        activeChipId="all"
        items={items}
        focusedItemIndex={1}
        miniPlayerActive={true}
      />
    );
    await flushReact();
    assertSafeAreaAndMaxLines(bridge);

    const pipMetrics = getTvArchiveGridMetrics(true);
    expect(pipMetrics.cols).toBe(2);
    const snap = bridge.getSceneSnapshot();
    const gridCardBoxes = Object.values(snap.nodes).filter(
      (n) => n.type === 'view' && n.layout.width === pipMetrics.cardWidth
    );
    expect(gridCardBoxes.length).toBe(4);
    for (const box of gridCardBoxes) {
      expect(box.layout.x + box.layout.width).toBeLessThanOrEqual(1376);
    }

    mounted.unmount();
    bridge.destroy();
  });

  it('renders VodCinemaTemplate with exact 2:3 poster ratios and zero MiniPlayer overlap', async () => {
    const items = Array.from({ length: 4 }, (_, i) => ({
      id: `vod_${i}`,
      title: `Cinema Title ${i + 1}`,
      metaText: `2025 · IMDb 8.${i}`,
      badgeText: `IMDb 8.${i}`,
      posterUri: `https://example.invalid/p_${i}.jpg`,
    }));

    const bridge = new CanvasHostBridge();
    const mounted = mountTvApp(
      <VodCinemaTemplate
        railTitle="Cinema"
        railItems={RAIL_ITEMS}
        activeRailId="sec2"
        headerActions={[{ id: 'search', label: 'Search' }]}
        countText="4"
        hero={{
          title: 'Cinema Title 1',
          synopsis: 'A sweeping cinematic story spanning multiple galaxies and generations.',
          metaText: '2025 · IMDb 8.0 · 120 min',
          badgeText: 'Featured',
        }}
        chips={CHIPS}
        activeChipId="all"
        items={items}
        focusedItemIndex={0}
        miniPlayerActive={false}
      />,
      bridge
    );

    await flushReact();
    assertSafeAreaAndMaxLines(bridge);

    const fullMetrics = getVodCinemaGridMetrics(false);
    expect(fullMetrics.cols).toBe(4);
    expect(fullMetrics.posterWidth).toBe(350);
    expect(fullMetrics.posterHeight).toBe(525);
    expect(fullMetrics.posterHeight / fullMetrics.posterWidth).toBe(1.5);

    let snap = bridge.getSceneSnapshot();
    const fullPosters = Object.values(snap.nodes).filter(
      (n) => n.type === 'image' && n.layout.width === 350 && n.layout.height === 525
    );
    expect(fullPosters.length).toBe(4);

    // Enable MiniPlayer -> cols switches from 4 to 3, poster 316x474, ends left of x=1376
    mounted.update(
      <VodCinemaTemplate
        railTitle="Cinema"
        railItems={RAIL_ITEMS}
        activeRailId="sec2"
        headerActions={[{ id: 'search', label: 'Search' }]}
        hero={{ title: 'Cinema Title 1', badgeText: 'Featured' }}
        chips={CHIPS}
        activeChipId="all"
        items={items}
        focusedItemIndex={0}
        miniPlayerActive={true}
      />
    );
    await flushReact();
    assertSafeAreaAndMaxLines(bridge);

    const pipMetrics = getVodCinemaGridMetrics(true);
    expect(pipMetrics.cols).toBe(3);
    expect(pipMetrics.posterWidth).toBe(316);
    expect(pipMetrics.posterHeight).toBe(474);
    expect(pipMetrics.posterHeight / pipMetrics.posterWidth).toBe(1.5);

    snap = bridge.getSceneSnapshot();
    const pipCardBoxes = Object.values(snap.nodes).filter(
      (n) =>
        n.type === 'view' &&
        n.layout.width === pipMetrics.cardWidth &&
        n.layout.height === pipMetrics.cardHeight
    );
    expect(pipCardBoxes.length).toBe(3);
    for (const box of pipCardBoxes) {
      expect(box.layout.x + box.layout.width).toBeLessThanOrEqual(1376);
    }

    mounted.unmount();
    bridge.destroy();
  });

  it('renders VideoStreamsTemplate with grid, stateCard, PiP layout, and slot overrides', async () => {
    const items = Array.from({ length: 8 }, (_, i) => ({
      id: `st_${i}`,
      title: `Stream Video ${i + 1}`,
      creator: `Creator ${i + 1}`,
      badgeText: i === 0 ? 'Live' : '12:34',
      isLiveBadge: i === 0,
      thumbnailUri: `https://example.invalid/t_${i}.jpg`,
    }));

    const bridge = new CanvasHostBridge();
    const mounted = mountTvApp(
      <VideoStreamsTemplate
        railTitle="Streams"
        railItems={RAIL_ITEMS}
        activeRailId="sec1"
        headerActions={[{ id: 'search', label: 'Search' }]}
        profile={{ name: 'Alex', avatarColor: '#34d399' }}
        folderBreadcrumb="Playlist One"
        statusText="8"
        chips={CHIPS}
        activeChipId="all"
        items={items}
        focusedItemIndex={0}
        miniPlayerActive={true}
      />,
      bridge
    );

    await flushReact();
    assertSafeAreaAndMaxLines(bridge);

    const pipMetrics = getVideoStreamsGridMetrics(true);
    expect(pipMetrics.cols).toBe(3);
    const snap = bridge.getSceneSnapshot();
    const pipCardBoxes = Object.values(snap.nodes).filter(
      (n) =>
        n.type === 'view' &&
        n.layout.width === pipMetrics.cardWidth &&
        n.layout.height === pipMetrics.cardHeight
    );
    expect(pipCardBoxes.length).toBe(6);
    for (const box of pipCardBoxes) {
      expect(box.layout.x + box.layout.width).toBeLessThanOrEqual(1376);
    }

    // State card & custom slot override
    mounted.update(
      <VideoStreamsTemplate
        railTitle="Streams"
        railItems={RAIL_ITEMS}
        activeRailId="sec1"
        items={[]}
        stateCard={{
          title: 'Sign in required',
          subtitle: 'Open Settings on phone',
          ctaLabel: 'Sign in',
          ctaFocused: true,
        }}
        renderRailFooter={() => (
          <View>
            <Text maxLines={1}>Custom Footer</Text>
          </View>
        )}
      />
    );
    await flushReact();
    assertSafeAreaAndMaxLines(bridge);
    const texts = Object.values(bridge.getSceneSnapshot().nodes)
      .filter((n) => n.type === 'text')
      .map((n) => n.text ?? '');
    expect(texts).toContain('Sign in required');
    expect(texts).toContain('Custom Footer');

    mounted.unmount();
    bridge.destroy();
  });

  it('defensively clamps oversized scrollRow across VodCinema, TvArchive, and VideoStreams templates (never blank grid)', async () => {
    const nineItems = Array.from({ length: 9 }, (_, i) => ({
      id: `item_${i}`,
      title: `Title ${i}`,
      posterUri: `https://example.invalid/p_${i}.jpg`,
      logoUri: `https://example.invalid/l_${i}.jpg`,
      thumbnailUri: `https://example.invalid/t_${i}.jpg`,
    }));

    const bridge = new CanvasHostBridge();
    const mounted = mountTvApp(
      <VodCinemaTemplate
        railTitle="Cinema"
        railItems={RAIL_ITEMS}
        activeRailId="sec1"
        items={nineItems}
        scrollRow={5}
      />,
      bridge
    );
    await flushReact();
    let texts = Object.values(bridge.getSceneSnapshot().nodes)
      .filter((n) => n.type === 'text')
      .map((n) => n.text ?? '');
    expect(texts).toContain('Title 8');

    mounted.update(
      <TvArchiveTemplate
        railTitle="Archive"
        railItems={RAIL_ITEMS}
        activeRailId="sec1"
        items={nineItems}
        scrollRow={5}
      />
    );
    await flushReact();
    texts = Object.values(bridge.getSceneSnapshot().nodes)
      .filter((n) => n.type === 'text')
      .map((n) => n.text ?? '');
    expect(texts).toContain('Title 8');

    mounted.update(
      <VideoStreamsTemplate
        railTitle="Streams"
        railItems={RAIL_ITEMS}
        activeRailId="sec1"
        items={nineItems}
        scrollRow={5}
      />
    );
    await flushReact();
    texts = Object.values(bridge.getSceneSnapshot().nodes)
      .filter((n) => n.type === 'text')
      .map((n) => n.text ?? '');
    expect(texts).toContain('Title 8');

    mounted.unmount();
    bridge.destroy();
  });

  it('renders VodCinemaTemplate 5-column collapsed-rail mode and TvArchiveTemplate borderless Split EPG mode within safe area', async () => {
    const bridge = new CanvasHostBridge();
    const vodItems = Array.from({ length: 5 }, (_, i) => ({
      id: `vod5_${i}`,
      title: `Film ${i + 1}`,
      posterUri: `https://example.invalid/p5_${i}.jpg`,
    }));

    const mounted = mountTvApp(
      <VodCinemaTemplate
        railTitle="Cinema"
        railItems={RAIL_ITEMS}
        activeRailId="sec2"
        railCollapsed={true}
        hero={{ title: 'Film 1', synopsis: 'Full-bleed hero' }}
        chips={CHIPS}
        activeChipId="all"
        items={vodItems}
        focusedItemIndex={0}
      />,
      bridge
    );
    await flushReact();
    assertSafeAreaAndMaxLines(bridge);

    const metrics5 = getVodCinemaGridMetrics(false, true);
    expect(metrics5.cols).toBe(5);
    const snap5 = bridge.getSceneSnapshot();
    const posters5 = Object.values(snap5.nodes).filter(
      (n) =>
        n.type === 'image' &&
        n.layout.width === metrics5.posterWidth &&
        n.layout.height === metrics5.posterHeight
    );
    expect(posters5).toHaveLength(5);

    // Split EPG / Archive layout (Option C)
    mounted.update(
      <TvArchiveTemplate
        railTitle="TV"
        railItems={RAIL_ITEMS}
        activeRailId="sec1"
        railCollapsed={true}
        layoutMode="split"
        hero={{ title: 'Evening News', subtitle: 'Channel 1 · 19:00–20:00', badgeText: 'Live', badgeActive: true }}
        chips={CHIPS}
        activeChipId="all"
        items={[
          { id: 'ch_1', channelNumber: 1, title: 'Channel One', programTitle: 'Evening News', progressFraction: 0.5, archiveHours: 72 },
          { id: 'ch_2', channelNumber: 2, title: 'Channel Two', programTitle: 'Documentary', progressFraction: 0.25, archiveHours: 48 },
        ]}
        focusedItemIndex={0}
        epgTitle="Schedule"
        epgPrograms={[
          { id: 'p1', timeLabel: '18:00', title: 'Archive Show', status: 'archive', statusLabel: 'Archive' },
          { id: 'p2', timeLabel: '19:00', title: 'Evening News', status: 'live', statusLabel: 'Live' },
          { id: 'p3', timeLabel: '20:00', title: 'Late Movie', status: 'future', statusLabel: 'Soon' },
        ]}
        focusedProgramIndex={1}
      />
    );
    await flushReact();
    assertSafeAreaAndMaxLines(bridge);
    const splitTexts = Object.values(bridge.getSceneSnapshot().nodes)
      .filter((n) => n.type === 'text')
      .map((n) => n.text ?? '');
    expect(splitTexts).toContain('Schedule');
    expect(splitTexts).toContain('Archive Show');
    expect(splitTexts).toContain('Evening News');

    mounted.unmount();
    bridge.destroy();
  });
});
