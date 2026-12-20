import { describe, expect, it } from 'vitest';
import {
  TvCatalogTemplate,
  TvLiveShellTemplate,
  TvOsHomeTemplate,
  TvOsSystemTemplate,
  Text,
  type ThemeMode,
} from '@tvos/ui-kit';
import {
  checkLoadingSettlingEmpty,
  checkModalContract,
  countFocusedNodes,
  countPrimaryCtas,
  findForbiddenTokens,
  renderSemanticTree,
} from '../src/testing/index.js';

const THEMES: readonly ThemeMode[] = ['light', 'dark'];

describe('@tvos/ui-kit Zero-Sidebar Templates parity matrix (screen x state x theme)', () => {
  it.each(THEMES)('renders TvOsHomeTemplate (%s) with AppDock, clock, and idle QR pairing', (theme) => {
    const activeTree = renderSemanticTree(
      <TvOsHomeTemplate
        title="Zephyr"
        clockLabel="20:42"
        networkLabel="Ethernet"
        apps={[
          { id: 'live', label: 'Live TV', brandMark: 'live-tv' },
          { id: 'streams', label: 'Streams', brandMark: 'video-stream' },
          { id: 'cast', label: 'Cast', brandMark: 'cast' },
          { id: 'settings', label: 'Settings', brandMark: 'settings' },
        ]}
        focusedAppIndex={0}
        resumePills={[{ id: 'r1', label: 'Continue Alpine Echoes' }]}
        keycapHints={[{ keyLabel: 'OK', actionLabel: 'Open' }]}
        theme={theme}
      />
    );

    expect(activeTree.elapsedMs).toBeLessThan(25);
    expect(activeTree.getTexts()).toContain('20:42');
    expect(activeTree.getTexts()).toContain('Live TV');
    expect(activeTree.getTexts()).not.toContain('Streams'); // focus-only label
    expect(countFocusedNodes(activeTree)).toBe(1);
    expect(countPrimaryCtas(activeTree)).toBeLessThanOrEqual(1);
    expect(findForbiddenTokens(activeTree)).toEqual([]);

    // Update into 30s idle dim state -> reveals QR pairing card and clears app focus
    activeTree.update(
      <TvOsHomeTemplate
        title="Zephyr"
        clockLabel="20:43"
        apps={[
          { id: 'live', label: 'Live TV', brandMark: 'live-tv' },
          { id: 'streams', label: 'Streams', brandMark: 'video-stream' },
        ]}
        focusedAppIndex={0}
        idleDimmed
        pairingCard={{
          title: 'Pair Companion',
          subtitle: 'Scan with phone camera',
          qrValue: 'http://192.168.1.50:8080/remote',
          pairingCode: 'ZPH-492',
        }}
        theme={theme}
      />
    );

    expect(activeTree.getTexts()).toContain('ZPH-492');
    expect(countFocusedNodes(activeTree)).toBe(0);
    activeTree.unmount();
  });

  it.each(THEMES)('renders TvOsSystemTemplate (%s) modal & settings modes honoring modal contract', (theme) => {
    const modalTree = renderSemanticTree(
      <TvOsSystemTemplate
        mode="modal"
        title="Phone Remote"
        subtitle="Pair your mobile companion over local Wi-Fi."
        primaryAction={{ label: 'Refresh Code', focused: true }}
        theme={theme}
      >
        <Text role="bodyMd" theme={theme}>
          Ready to pair
        </Text>
      </TvOsSystemTemplate>
    );

    expect(
      checkModalContract(modalTree, {
        title: 'Phone Remote',
        subtitle: 'Pair your mobile companion over local Wi-Fi.',
      })
    ).toEqual([]);
    expect(findForbiddenTokens(modalTree)).toEqual([]);
    modalTree.unmount();

    const settingsTree = renderSemanticTree(
      <TvOsSystemTemplate
        mode="settings"
        title="Settings"
        subtitle="Device preferences and connected accounts."
        categories={[
          { id: 'language', label: 'Language', icon: 'language', valuePreview: 'English' },
          { id: 'audio', label: 'Audio', icon: 'volumeUp', valuePreview: 'HDMI' },
        ]}
        activeCategoryId="language"
        focusedCategoryIndex={0}
        theme={theme}
      >
        <Text role="bodyMd" theme={theme}>
          English
        </Text>
      </TvOsSystemTemplate>
    );

    expect(
      checkModalContract(settingsTree, {
        title: 'Settings',
        subtitle: 'Device preferences and connected accounts.',
      })
    ).toEqual([]);
    expect(countFocusedNodes(settingsTree)).toBe(1);
    settingsTree.unmount();
  });

  it.each(THEMES)('renders TvLiveShellTemplate (%s) across populated, archive flip, settling, and empty states', (theme) => {
    const populated = renderSemanticTree(
      <TvLiveShellTemplate
        appName="Live TV"
        navItems={[
          { id: 'live', label: 'Live' },
          { id: 'movies', label: 'Movies' },
        ]}
        activeNavId="live"
        filters={[
          { id: 'all', label: 'All' },
          { id: 'sports', label: 'Sports' },
        ]}
        activeFilterId="all"
        channels={[
          {
            id: 'ch1',
            title: 'Horizon Live',
            channelNumber: 1,
            programTitle: 'Evening News',
            timeRange: '20:00 – 21:00',
            progress: 0.5,
          },
          {
            id: 'ch2',
            title: 'Arena One',
            channelNumber: 2,
            programTitle: 'Hidden Resting Program',
            timeRange: '20:30 – 22:00',
            progress: 0.2,
          },
        ]}
        focusedChannelIndex={0}
        scrubber={{
          progress: 0.5,
          elapsedLabel: '30:00',
          durationLabel: '60:00',
          isLive: true,
        }}
        theme={theme}
      />
    );

    expect(populated.getTexts()).toContain('01 · Horizon Live');
    expect(populated.getTexts()).toContain('Evening News · 20:00 – 21:00');
    expect(populated.getTexts()).toContain('Arena One');
    expect(populated.getTexts()).not.toContain('Hidden Resting Program · 20:30 – 22:00');
    expect(countFocusedNodes(populated)).toBe(1);
    expect(countPrimaryCtas(populated)).toBeLessThanOrEqual(1);
    expect(findForbiddenTokens(populated)).toEqual([]);
    populated.unmount();

    const settling = renderSemanticTree(
      <TvLiveShellTemplate
        appName="Live TV"
        navItems={[{ id: 'live', label: 'Live' }]}
        activeNavId="live"
        channels={[]}
        settling
        emptyTitle="No channels available"
        theme={theme}
      />
    );
    expect(
      checkLoadingSettlingEmpty(settling, {
        loading: false,
        settling: true,
        itemCount: 0,
        emptyTitle: 'No channels available',
      })
    ).toEqual([]);
    settling.unmount();

    const empty = renderSemanticTree(
      <TvLiveShellTemplate
        appName="Live TV"
        navItems={[{ id: 'live', label: 'Live' }]}
        activeNavId="live"
        channels={[]}
        emptyTitle="No channels available"
        theme={theme}
      />
    );
    expect(
      checkLoadingSettlingEmpty(empty, {
        loading: false,
        settling: false,
        itemCount: 0,
        emptyTitle: 'No channels available',
      })
    ).toEqual([]);
    empty.unmount();
  });

  const CATALOG_MATRIX: ReadonlyArray<{
    id: string;
    tileVariant: 'poster' | 'video';
    loading: boolean;
    settling: boolean;
    itemCount: number;
    theme: ThemeMode;
  }> = [
    { id: 'poster-populated-light', tileVariant: 'poster', loading: false, settling: false, itemCount: 5, theme: 'light' },
    { id: 'poster-settling-light', tileVariant: 'poster', loading: false, settling: true, itemCount: 0, theme: 'light' },
    { id: 'poster-loading-dark', tileVariant: 'poster', loading: true, settling: false, itemCount: 0, theme: 'dark' },
    { id: 'poster-empty-dark', tileVariant: 'poster', loading: false, settling: false, itemCount: 0, theme: 'dark' },
    { id: 'video-populated-light', tileVariant: 'video', loading: false, settling: false, itemCount: 4, theme: 'light' },
    { id: 'video-settling-dark', tileVariant: 'video', loading: false, settling: true, itemCount: 0, theme: 'dark' },
  ];

  it.each(CATALOG_MATRIX)('TvCatalogTemplate parity: $id', (tc) => {
    const items = Array.from({ length: tc.itemCount }, (_, idx) => ({
      id: `item-${idx}`,
      title: `Title ${idx + 1}`,
      subtitle: '2026 · 4K',
      imageUri: `https://cdn.example/item-${idx}.jpg`,
      durationLabel: '42:18',
    }));

    const tree = renderSemanticTree(
      <TvCatalogTemplate
        appName="Cinema App"
        navItems={[
          { id: 'featured', label: 'Featured' },
          { id: 'catalog', label: 'Catalog' },
        ]}
        activeNavId="featured"
        tileVariant={tc.tileVariant}
        items={items}
        focusedItemIndex={tc.itemCount > 0 ? 0 : -1}
        loading={tc.loading}
        settling={tc.settling}
        emptyTitle="Nothing here yet"
        theme={tc.theme}
      />
    );

    expect(
      checkLoadingSettlingEmpty(tree, {
        loading: tc.loading,
        settling: tc.settling,
        itemCount: tc.itemCount,
        emptyTitle: 'Nothing here yet',
      })
    ).toEqual([]);
    expect(findForbiddenTokens(tree)).toEqual([]);
    if (tc.itemCount > 0 && !tc.settling) {
      expect(tree.getTexts()).toContain('Title 1');
      expect(tree.getTexts()).not.toContain('Title 2'); // focus-only caption
      expect(countFocusedNodes(tree)).toBe(1);
    }
    expect(tree.toSnapshot().length).toBeGreaterThan(0);
    tree.unmount();
  });
});
