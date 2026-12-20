import { describe, expect, it } from 'vitest';
import {
  AppDock,
  AppPillNav,
  ChannelListRow,
  EmptyState,
  FilterPills,
  GlassButton,
  GlassDrillCard,
  GlassModal,
  GlassSkeletonGrid,
  GlassSkeletonRow,
  GlassToast,
  KeycapHint,
  LanguageSelector,
  OptionRow,
  PosterTile,
  QrPairingCard,
  SettingsList,
  Stack,
  StatusPill,
  StatusRowCard,
  StepList,
  Text,
  TimelineScrubber,
  TvKeyboard,
  VideoTile,
} from '@tvos/ui-kit';
import {
  checkModalContract,
  countFocusedNodes,
  countPrimaryCtas,
  findForbiddenTokens,
  renderSemanticTree,
} from '../src/testing/index.js';

describe('@tvos/ui-kit Zone A1 Spatial Frosted-Glass composites (< 5 ms in-memory harness)', () => {
  it('renders AppPillNav and FilterPills with single focused pill and zero dingbats', () => {
    const tree = renderSemanticTree(
      <Stack direction="column" gap={16}>
        <AppPillNav
          appName="Cinema App"
          appIcon="movies"
          items={[
            { id: 'featured', label: 'Featured' },
            { id: 'catalog', label: 'Catalog' },
            { id: 'live', label: 'Live' },
            { id: 'saved', label: 'Saved' },
          ]}
          activeId="featured"
          focusedIndex={0}
        />
        <FilterPills
          items={[
            { id: 'all', label: 'All' },
            { id: 'cinema', label: 'Cinema' },
            { id: 'sports', label: 'Sports' },
          ]}
          activeId="all"
        />
      </Stack>
    );

    expect(tree.elapsedMs).toBeLessThan(25);
    const texts = tree.getTexts();
    expect(texts).toContain('Cinema App');
    expect(texts).toContain('Featured');
    expect(texts).toContain('Sports');
    expect(countFocusedNodes(tree)).toBe(1);
    expect(findForbiddenTokens(tree)).toEqual([]);
    tree.unmount();
  });

  it('enforces ChannelListRow progressive disclosure (1-line resting vs expanded focused) and in-card archive flip', () => {
    const liveTree = renderSemanticTree(
      <GlassDrillCard width={390}>
        <ChannelListRow
          title="Horizon Live"
          programTitle="Hidden When Unfocused"
          timeRange="19:00 – 20:00"
          progress={0.4}
          focused={false}
        />
        <ChannelListRow
          title="Stream Channel"
          programTitle="Alpine Echoes"
          timeRange="20:15 – 22:00"
          progress={0.66}
          focused={true}
        />
      </GlassDrillCard>
    );

    const liveTexts = liveTree.getTexts();
    expect(liveTexts).toContain('Horizon Live');
    expect(liveTexts).not.toContain('Hidden When Unfocused · 19:00 – 20:00');
    expect(liveTexts).toContain('Stream Channel');
    expect(liveTexts).toContain('Alpine Echoes · 20:15 – 22:00');
    expect(countFocusedNodes(liveTree)).toBe(1);
    expect(findForbiddenTokens(liveTree)).toEqual([]);
    liveTree.unmount();

    const flipTree = renderSemanticTree(
      <GlassDrillCard
        width={390}
        flippedTitle="Stream Channel"
        flippedSubtitle="Catch-Up Archive"
        backFocused
      >
        <ChannelListRow
          title="Morning News"
          timeRange="09:00 – 10:00"
          mode="archive"
          focused={false}
        />
      </GlassDrillCard>
    );

    expect(flipTree.getTexts()).toContain('Catch-Up Archive');
    expect(flipTree.getTexts()).toContain('Morning News');
    expect(countFocusedNodes(flipTree)).toBe(1);
    flipTree.unmount();
  });

  it('enforces focus-only captions on PosterTile (2:3) and VideoTile (16:9)', () => {
    const restingTree = renderSemanticTree(
      <Stack direction="row" gap={16}>
        <PosterTile
          title="Hidden Poster Title"
          subtitle="2026 · Drama"
          posterUri="https://cdn.example/poster.jpg"
          focused={false}
        />
        <VideoTile
          title="Hidden Video Title"
          subtitle="4K HDR"
          thumbnailUri="https://cdn.example/thumb.jpg"
          durationLabel="42:18"
          focused={false}
        />
      </Stack>
    );

    expect(restingTree.getTexts()).toEqual([]);
    expect(countFocusedNodes(restingTree)).toBe(0);
    restingTree.unmount();

    const focusedTree = renderSemanticTree(
      <Stack direction="row" gap={16}>
        <PosterTile
          title="Featured Film"
          subtitle="2026 · Drama · 4K"
          posterUri="https://cdn.example/poster.jpg"
          focused={true}
        />
        <VideoTile
          title="Fjord Chronicles"
          subtitle="4K HDR · Documentary"
          thumbnailUri="https://cdn.example/thumb.jpg"
          durationLabel="42:18"
          focused={true}
        />
      </Stack>
    );

    const focusedTexts = focusedTree.getTexts();
    expect(focusedTexts).toContain('Featured Film');
    expect(focusedTexts).toContain('Fjord Chronicles');
    expect(focusedTexts).toContain('42:18');
    expect(countFocusedNodes(focusedTree)).toBe(2);
    focusedTree.unmount();
  });

  it('enforces GlassModal contract (title, subtitle, vector × close, <= 1 Primary CTA)', () => {
    const tree = renderSemanticTree(
      <GlassModal
        title="Audio & Subtitles"
        subtitle="Select spatial audio track and caption language for this stream."
        primaryAction={{ label: 'Apply Track', focused: true }}
        secondaryActions={[
          { id: 'orig', label: 'Original · 5.1', variant: 'tonal' },
          { id: 'reset', label: 'Reset', variant: 'ghost' },
        ]}
      >
        <OptionRow label="English · Atmos" selected focused={false} />
      </GlassModal>
    );

    expect(
      checkModalContract(tree, {
        title: 'Audio & Subtitles',
        subtitle: 'Select spatial audio track and caption language for this stream.',
      })
    ).toEqual([]);
    expect(countPrimaryCtas(tree)).toBe(1);
    expect(countFocusedNodes(tree)).toBe(1);
    expect(findForbiddenTokens(tree)).toEqual([]);
    tree.unmount();
  });

  it('renders QrPairingCard, TimelineScrubber, AppDock, GlassToast, TvKeyboard, SettingsList, and skeletons cleanly', () => {
    const tree = renderSemanticTree(
      <Stack direction="column" gap={16}>
        <AppDock
          items={[
            { id: 'live', label: 'Live TV', brandMark: 'live-tv' },
            { id: 'streams', label: 'Streams', brandMark: 'video-stream' },
            { id: 'cast', label: 'Cast', brandMark: 'cast' },
            { id: 'settings', label: 'Settings', brandMark: 'settings' },
          ]}
          focusedIndex={0}
        />
        <QrPairingCard
          title="Pair Companion"
          subtitle="Scan with phone camera"
          qrValue="http://192.168.1.10:8080/remote"
          pairingCode="ZPH-492"
        />
        <TimelineScrubber
          progress={0.42}
          elapsedLabel="28:14"
          durationLabel="1:04:50"
          paused={false}
        />
        <GlassToast message="Added to Saved" tone="success" />
        <StatusPill label="LIVE" tone="live" showDot />
        <KeycapHint keyLabel="OK" actionLabel="Watch" />
        <GlassButton label="Glass Tonal" variant="tonal" />
        <StatusRowCard title="Media Account" statusLabel="Connected" statusTone="success" actionLabel="Sign out" />
        <StepList steps={[{ id: '1', label: 'Open companion', status: 'done' }, { id: '2', label: 'Enter code', status: 'current' }]} />
        <LanguageSelector selectedId="en" focusedIndex={2} maxVisibleOptions={4} />
        <TvKeyboard value="alpine" focusedRow={0} focusedCol={0} presets={['News', 'Cinema']} />
        <SettingsList
          title="System Settings"
          subtitle="Configure language, audio, and network."
          categories={[{ id: 'lang', label: 'Language', icon: 'language', valuePreview: 'English' }]}
          activeCategoryId="lang"
          focusedCategoryIndex={0}
        >
          <Text role="bodyMd">English</Text>
        </SettingsList>
        <GlassSkeletonRow />
        <GlassSkeletonGrid columns={3} rows={1} />
        <EmptyState title="No matches" subtitle="Try another search." />
      </Stack>
    );

    const texts = tree.getTexts();
    expect(texts).toContain('Live TV');
    expect(texts).not.toContain('Streams'); // AppDockTile showLabelOnlyOnFocus default
    expect(texts).toContain('ZPH-492');
    expect(texts).toContain('28:14');
    expect(texts).toContain('Added to Saved');
    expect(texts).toContain('System Settings');
    expect(findForbiddenTokens(tree)).toEqual([]);
    tree.unmount();
  });
});
