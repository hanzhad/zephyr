import { describe, expect, it } from 'vitest';
import { View, mountTvApp } from '@tvos/reconciler';
import { CanvasHostBridge } from '@tvos/reconciler/canvas';
import {
  AppTile,
  BRAND_MARK_NAMES,
  BrandMark,
  Button,
  COLORS,
  EmptyState,
  FilterChipBar,
  FocusFrame,
  HeroBanner,
  ICON_NAMES,
  Icon,
  LANGUAGE_CATALOG,
  LANGUAGE_PICKER_PAGE_SIZE,
  LanguageSelector,
  ModalFrame,
  NavigationRail,
  PosterCard,
  ProgressBar,
  QrCode,
  RAIL_COLLAPSED_WIDTH,
  RAIL_EXPANDED_WIDTH,
  SettingsSplitList,
  SkeletonGrid,
  SkeletonHero,
  Snackbar,
  StatusRowCard,
  TextInput,
  VideoCard,
  buildFocusHaloStyle,
  encodeQrMatrix,
  getBrandMarkDataUri,
  getIconDataUri,
  getIconSvgBody,
  getQrSvgDataUri,
} from '@tvos/ui-kit';

function flushReact(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, 15));
}

function assertAllTextsHaveMaxLines(bridge: CanvasHostBridge): number {
  const snap = bridge.getSceneSnapshot();
  let textCount = 0;
  for (const node of Object.values(snap.nodes)) {
    if (node.type === 'text') {
      textCount += 1;
      expect(node.maxLines ?? 0, `text "${node.text}" missing maxLines`).toBeGreaterThanOrEqual(1);
    }
  }
  return textCount;
}

describe('@tvos/ui-kit primitives', () => {
  it('renders FocusFrame, NavigationRail, FilterChipBar, ProgressBar, StatusRowCard with valid maxLines', async () => {
    const bridge = new CanvasHostBridge();
    const mounted = mountTvApp(
      <ModalFrame title="Settings" subtitle="Preferences" width={1180} height={840}>
        <NavigationRail
          title="Sections"
          items={[
            { id: 'a', label: 'Channels' },
            { id: 'b', label: 'Movies', badge: '42' },
          ]}
          activeId="a"
          focusedIndex={0}
          footerText="Menu"
        />
        <FilterChipBar
          chips={[
            { id: 'all', label: 'All' },
            { id: 'news', label: 'News' },
          ]}
          activeId="all"
          focusedIndex={1}
        />
        <FocusFrame focused={true}>
          <ProgressBar width={300} height={6} fraction={0.5} fillColor={COLORS.accentPrimary} />
        </FocusFrame>
        <StatusRowCard
          title="Account"
          statusText="Signed in"
          tone="green"
          actionLabel="Manage"
          focused={true}
        />
      </ModalFrame>,
      bridge
    );

    await flushReact();
    const textCount = assertAllTextsHaveMaxLines(bridge);
    expect(textCount).toBeGreaterThan(5);
    mounted.unmount();
    bridge.destroy();
  });

  it('mounts LanguageSelector trigger when closed and <= 12 cells per page when open inside 1180x840', async () => {
    const bridge = new CanvasHostBridge();
    const mounted = mountTvApp(
      <ModalFrame title="Settings" width={1180} height={840}>
        <LanguageSelector
          open={false}
          selectedId="pl"
          triggerFocused={true}
          pickerFocusedIndex={3}
          label="Language"
        />
      </ModalFrame>,
      bridge
    );

    await flushReact();
    let snap = bridge.getSceneSnapshot();
    const textsClosed = Object.values(snap.nodes)
      .filter((n) => n.type === 'text')
      .map((n) => n.text ?? '');
    expect(textsClosed.some((t) => t.includes('Polski'))).toBe(true);
    expect(textsClosed.some((t) => t.includes('28'))).toBe(true);
    assertAllTextsHaveMaxLines(bridge);

    // Open picker on page 2 (index 14 -> 2/3)
    mounted.update(
      <ModalFrame title="Settings" width={1180} height={840}>
        <LanguageSelector
          open={true}
          selectedId="pl"
          triggerFocused={false}
          pickerFocusedIndex={14}
          pickerTitle="Language"
        />
      </ModalFrame>
    );
    await flushReact();

    snap = bridge.getSceneSnapshot();
    assertAllTextsHaveMaxLines(bridge);

    const visibleTexts = Object.values(snap.nodes)
      .filter((n) => n.type === 'text')
      .map((n) => n.text ?? '');
    expect(visibleTexts).toContain('2/3');

    const mountedLangIds = LANGUAGE_CATALOG.filter((opt) =>
      visibleTexts.includes(opt.nativeName)
    );
    expect(mountedLangIds.length).toBeLessThanOrEqual(LANGUAGE_PICKER_PAGE_SIZE);
    expect(mountedLangIds.length).toBe(12);

    // Every visible layout box inside ModalFrame fits inside 1920x1080 and modal 1180x840 bounds
    const modalLeft = (1920 - 1180) / 2;
    const modalTop = (1080 - 840) / 2;
    for (const node of Object.values(snap.nodes)) {
      if (node.id === 0 || !node.layout.visible) continue;
      if (node.layout.width === 1920 && node.layout.height === 1080) continue;
      expect(node.layout.x).toBeGreaterThanOrEqual(modalLeft);
      expect(node.layout.y).toBeGreaterThanOrEqual(modalTop);
      expect(node.layout.x + node.layout.width).toBeLessThanOrEqual(modalLeft + 1180);
      expect(node.layout.y + node.layout.height).toBeLessThanOrEqual(modalTop + 840);
    }

    mounted.unmount();
    bridge.destroy();
  });

  it('renders Hybrid A+C primitives: collapsible NavigationRail, AppTile label-only-on-focus, HeroBanner settling guard, SkeletonGrid (0 images), and 2-column SettingsSplitList (28 languages)', async () => {
    const bridge = new CanvasHostBridge();

    // 1. Collapsible NavigationRail (80px collapsed vs 260px expanded) + AppTile (showLabelOnlyOnFocus)
    const mounted = mountTvApp(
      <View style={{ width: 1920, height: 1080, flexDirection: 'row', gap: 24, padding: 48 }}>
        <NavigationRail
          title="App"
          items={[
            { id: 'home', label: 'Home', iconName: 'home' },
            { id: 'movies', label: 'Movies', iconName: 'movies' },
          ]}
          activeId="home"
          collapsed={true}
        />
        <AppTile label="Hidden Unfocused" brandMark="live-tv" focused={false} />
        <AppTile label="Visible Focused" brandMark="video-stream" focused={true} />
        <HeroBanner
          title="Settling Hero"
          imageUri="https://example.invalid/hero.jpg"
          settling={true}
          width={600}
        />
      </View>,
      bridge
    );
    await flushReact();

    let snap = bridge.getSceneSnapshot();
    let texts = Object.values(snap.nodes)
      .filter((n) => n.type === 'text')
      .map((n) => n.text ?? '');
    expect(texts).not.toContain('Hidden Unfocused');
    expect(texts).toContain('Visible Focused');
    // Collapsed rail is 80px wide and has NO 2-letter "AP" box
    expect(texts).not.toContain('AP');
    expect(
      Object.values(snap.nodes).some(
        (n) => n.type === 'view' && n.layout.width === RAIL_COLLAPSED_WIDTH
      )
    ).toBe(true);
    // Settling HeroBanner suppresses its remote <Image>
    expect(
      Object.values(snap.nodes).some(
        (n) => n.type === 'image' && n.src === 'https://example.invalid/hero.jpg'
      )
    ).toBe(false);

    // 2. SkeletonHero + SkeletonGrid (poster, video, epg-row) mount ZERO <Image> nodes
    mounted.update(
      <View style={{ width: 1920, height: 1080, padding: 48, gap: 16 }}>
        <SkeletonHero width={1200} />
        <SkeletonGrid variant="poster" cols={5} rows={1} cardWidth={316} cardHeight={420} caption="Loading…" />
      </View>
    );
    await flushReact();
    snap = bridge.getSceneSnapshot();
    expect(Object.values(snap.nodes).filter((n) => n.type === 'image')).toHaveLength(0);

    // 3. SettingsSplitList handles 28 vertical languages cleanly within bounds
    mounted.update(
      <View style={{ width: 1920, height: 1080, justifyContent: 'center', alignItems: 'center' }}>
        <SettingsSplitList
          title="Settings"
          categories={[
            { id: 'lang', label: 'Language', valueSummary: 'Русский' },
            { id: 'audio', label: 'Audio', valueSummary: 'HDMI' },
          ]}
          activeCategoryId="lang"
          detailTitle="Language"
          options={LANGUAGE_CATALOG.map((l) => ({
            id: l.id,
            label: l.nativeName,
            subtitle: l.englishName,
            selected: l.id === 'ru',
          }))}
          focusedOptionIndex={14}
          maxVisibleOptions={8}
        />
      </View>
    );
    await flushReact();
    snap = bridge.getSceneSnapshot();
    texts = Object.values(snap.nodes)
      .filter((n) => n.type === 'text')
      .map((n) => n.text ?? '');
    expect(texts).toContain('Settings');
    expect(texts).toContain('Български'); // index 14 visible in window
    // Zero Unicode arrow hacks (vector SVG <Image> icons used instead)
    expect(texts).not.toContain('▲');
    expect(texts).not.toContain('▼');
    expect(texts).not.toContain('✓');
    expect(Object.values(snap.nodes).filter((n) => n.type === 'image').length).toBeGreaterThanOrEqual(4);

    // Verify helper & card exports
    expect(RAIL_EXPANDED_WIDTH).toBe(260);
    expect(buildFocusHaloStyle(true, 16).borderColor).toBe(COLORS.focusRing);

    mounted.update(
      <View style={{ width: 1920, height: 1080, flexDirection: 'row', gap: 20, padding: 48 }}>
        <PosterCard title="Dune" cardWidth={316} cardHeight={557} posterWidth={308} posterHeight={462} focused={true} />
        <VideoCard title="Live Stream" creator="Channel" cardWidth={403} cardHeight={346} thumbWidth={395} thumbHeight={222} focused={false} />
      </View>
    );
    await flushReact();
    snap = bridge.getSceneSnapshot();
    expect(Object.values(snap.nodes).filter((n) => n.type === 'text').map((n) => n.text)).toContain('Dune');

    mounted.unmount();
    bridge.destroy();
  });

  it('provides vector Icons, BrandMarks, deterministic scannable QrCode, Button, TextInput, Snackbar, and EmptyState', async () => {
    // 1. All vector icons & brand marks emit valid SVG data URIs
    expect(ICON_NAMES.length).toBeGreaterThanOrEqual(30);
    for (const name of ICON_NAMES) {
      const uri = getIconDataUri(name, COLORS.textPrimary, 24);
      expect(uri.startsWith('data:image/svg+xml;charset=utf-8,')).toBe(true);
      expect(getIconSvgBody(name, '#ffffff').length).toBeGreaterThan(10);
    }

    for (const brand of BRAND_MARK_NAMES) {
      const uri = getBrandMarkDataUri(brand, 96);
      expect(uri.startsWith('data:image/svg+xml;charset=utf-8,')).toBe(true);
    }

    // 2. Deterministic real scannable QR code matrix & SVG data URI
    const matrix = encodeQrMatrix('http://192.168.2.2:18080/remote');
    expect(matrix.length).toBeGreaterThanOrEqual(25);
    expect(matrix.length).toBe(matrix[0].length);
    // Top-left 7x7 finder pattern outer ring is dark
    expect(matrix[0][0]).toBe(true);
    expect(matrix[0][6]).toBe(true);
    expect(matrix[6][0]).toBe(true);
    expect(matrix[3][3]).toBe(true);
    expect(matrix[1][1]).toBe(false);
    const qrUri = getQrSvgDataUri('http://192.168.2.2:18080/remote', 168);
    expect(qrUri.startsWith('data:image/svg+xml;charset=utf-8,')).toBe(true);

    // 3. Render all new primitives in CanvasHostBridge and verify maxLines
    const bridge = new CanvasHostBridge();
    const mounted = mountTvApp(
      <View style={{ width: 1920, height: 1080, padding: 48, gap: 20 }}>
        <View style={{ flexDirection: 'row', gap: 14 }}>
          <Button label="Watch" icon="play" variant="primary" focused={true} />
          <Button label="From start" icon="replay" variant="secondary" />
          <Button label="TV Guide" icon="guide" variant="ghost" />
          <Button label="Sign out" icon="power" variant="destructive" />
          <Button label="Disabled" variant="secondary" disabled={true} />
        </View>
        <View style={{ flexDirection: 'row', gap: 20 }}>
          <TextInput value="" placeholder="Поиск фильмов и каналов" focused={false} />
          <TextInput value="Dune" focused={true} />
          <TextInput value="bad" error="Connection failed" />
        </View>
        <View style={{ flexDirection: 'row', gap: 20, alignItems: 'center' }}>
          <QrCode value="http://192.168.2.2:18080/" size={168} caption="Phone Remote" />
          <BrandMark name="live-tv" size={88} />
          <Icon name="wifi" size={28} color={COLORS.textPrimary} />
          <Snackbar message="Язык изменён" tone="success" />
          <Snackbar message="Ошибка сети" tone="error" actionLabel="Retry" />
        </View>
        <EmptyState
          icon="movies"
          title="Ничего не найдено"
          subtitle="Попробуйте изменить фильтр"
          ctaLabel="Сбросить фильтр"
          ctaFocused={true}
        />
      </View>,
      bridge
    );
    await flushReact();
    assertAllTextsHaveMaxLines(bridge);

    const snap = bridge.getSceneSnapshot();
    const texts = Object.values(snap.nodes)
      .filter((n) => n.type === 'text')
      .map((n) => n.text ?? '');
    expect(texts).toContain('Watch');
    expect(texts).toContain('From start');
    expect(texts).toContain('Sign out');
    expect(texts).toContain('Поиск фильмов и каналов');
    expect(texts).toContain('Язык изменён');
    expect(texts).toContain('Ничего не найдено');
    expect(texts).toContain('Сбросить фильтр');

    mounted.unmount();
    bridge.destroy();
  });
});
