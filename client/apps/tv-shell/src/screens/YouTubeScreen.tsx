import { useRef, type ReactElement } from 'react';
import {
  formatDurationMs,
  sanitizeOnboardingInput,
  t,
  type LocaleCode,
} from '@tvos/protocol';
import {
  AMBIENT_BACKDROP_DARK_URI,
  AMBIENT_BACKDROP_LIGHT_URI,
  AppPillNav,
  Box,
  GlassButton,
  GlassCard,
  ImageBox,
  QrPairingCard,
  RADII,
  SAFE_MARGIN,
  SPACING,
  Stack,
  StatusPill,
  StepList,
  Text,
  TV_HEIGHT,
  TV_WIDTH,
  TvCatalogTemplate,
  type AppPillNavItem,
  type CatalogItem,
  type FilterPillItem,
  type StepItem,
  type ThemeMode,
} from '@tvos/ui-kit';
import type { FocusState } from '../focus-engine.js';
import type { TvShellStore } from '../hooks/useTvShellStore.js';

export interface YouTubeScreenProps {
  store: TvShellStore;
  theme?: ThemeMode;
}

const MUSIC_LABELS: Record<LocaleCode, string> = {
  en: 'Music',
  ru: 'Музыка',
  uk: 'Музика',
};

const VISIBLE_GRID_ROWS = 2;

function resolveNavSectionId(section: string): string {
  switch (section) {
    case 'recommendations':
    case 'home':
      return 'recommendations';
    case 'subscriptions':
      return 'subscriptions';
    case 'live':
    case 'trending':
      return 'live';
    case 'music':
    case 'playlists':
    case 'watch_later':
    case 'history':
      return 'music';
    case 'search':
      return 'search';
    default:
      return 'recommendations';
  }
}

export function YouTubeScreen({
  store,
  theme = 'light',
}: YouTubeScreenProps): ReactElement {
  const {
    locale,
    focus,
    system,
    onboardingDocs,
    youtubeItems,
    youtubeChips,
    youtubeFilter,
    youtubePendingFilter,
    youtubeQuery,
    youtubeNavStack,
    youtubeStateCard,
    youtubeLoading,
    youtubeSettling,
    miniPlayerActive,
  } = store;

  const activeModalOpen = store.activeModal !== null;
  const isFocused = (zone: FocusState['zone'], index: number): boolean =>
    !activeModalOpen && focus.zone === zone && focus.index === index;

  const currentFolder = youtubeNavStack[youtubeNavStack.length - 1] ?? null;

  // Strictly YouTube internal sections only (Home · Subscriptions · Live · Music · Search).
  // Never renders other provider apps (SWEET.TV) or OS Settings.
  const navItems: readonly AppPillNavItem[] = [
    {
      id: 'recommendations',
      label: t(locale, 'youtube.sectionRecommendations'),
    },
    {
      id: 'subscriptions',
      label: t(locale, 'youtube.sectionSubscriptions'),
    },
    {
      id: 'live',
      label: t(locale, 'youtube.kindLive'),
    },
    {
      id: 'music',
      label: MUSIC_LABELS[locale] ?? MUSIC_LABELS.en,
    },
  ];

  const activeNavId = resolveNavSectionId(focus.youtubeSection);

  let focusedNavIndex = -1;
  let searchFocused = false;
  if (!activeModalOpen) {
    if (focus.zone === 'youtube_rail') {
      if (activeNavId === 'search' || focus.index >= navItems.length) {
        searchFocused = true;
      } else {
        const matchedIdx = navItems.findIndex((item) => item.id === activeNavId);
        focusedNavIndex =
          matchedIdx >= 0
            ? matchedIdx
            : Math.max(0, Math.min(focus.index, navItems.length - 1));
      }
    } else if (focus.zone === 'youtube_header') {
      searchFocused = true;
    }
  }

  // Reset scrollRow to 0 immediately when section, filter, search query, or folder changes.
  const activeFilterId = youtubePendingFilter ?? youtubeFilter;
  const scopeKey = `${focus.youtubeSection}|${activeFilterId}|${youtubeQuery}|${currentFolder?.key ?? ''}`;
  const scrollScopeRef = useRef<{
    scopeKey: string;
    resetPending: boolean;
    lastStoreScrollRow: number;
  }>({
    scopeKey,
    resetPending: false,
    lastStoreScrollRow: focus.gridScrollRow,
  });

  if (scrollScopeRef.current.scopeKey !== scopeKey) {
    scrollScopeRef.current = {
      scopeKey,
      resetPending: true,
      lastStoreScrollRow: focus.gridScrollRow,
    };
  } else if (scrollScopeRef.current.lastStoreScrollRow !== focus.gridScrollRow) {
    scrollScopeRef.current.resetPending = false;
    scrollScopeRef.current.lastStoreScrollRow = focus.gridScrollRow;
  }

  const columns = miniPlayerActive ? 3 : 4;
  const catalogItems: CatalogItem[] = youtubeItems.map((item) => {
    const durationLabel = item.isLive
      ? t(locale, 'youtube.kindLive')
      : item.kind === 'youtube_playlist'
        ? t(locale, 'youtube.kindPlaylist')
        : item.kind === 'youtube_channel'
          ? t(locale, 'youtube.kindChannel')
          : item.durationMs
            ? formatDurationMs(item.durationMs)
            : undefined;

    return {
      id: item.id,
      title: item.title,
      subtitle: item.channelTitle ?? item.subtitle,
      imageUri: item.posterUri || undefined,
      durationLabel,
      isLive: Boolean(item.isLive),
    };
  });

  const totalCount = catalogItems.length;
  const maxScrollRow = Math.max(
    0,
    Math.ceil(totalCount / columns) - VISIBLE_GRID_ROWS
  );
  const rawScrollRow = scrollScopeRef.current.resetPending
    ? 0
    : focus.gridScrollRow;
  const effectiveScrollRow = Math.max(0, Math.min(rawScrollRow, maxScrollRow));

  const startIndex = effectiveScrollRow * columns;
  const endIndex = startIndex + columns * VISIBLE_GRID_ROWS;
  const visibleItems = catalogItems.slice(startIndex, endIndex);

  // Clamp focus strictly to [0, count - 1] when grid has focus.
  const rawGridFocus =
    !activeModalOpen && focus.zone === 'youtube_grid' ? focus.index : -1;
  const clampedGlobalFocus =
    rawGridFocus >= 0 && totalCount > 0
      ? Math.max(0, Math.min(rawGridFocus, totalCount - 1))
      : -1;
  const visibleFocusedIndex =
    clampedGlobalFocus >= startIndex && clampedGlobalFocus < endIndex
      ? clampedGlobalFocus - startIndex
      : -1;

  const isBusy = youtubeLoading || youtubeSettling;

  // Dedicated Spatial Frosted-Glass API key setup wizard when API key is missing.
  if (!isBusy && youtubeStateCard === 'need_key') {
    const rawKeysDoc =
      onboardingDocs.find(
        (doc) => doc.service === 'youtube' && doc.flow === 'keys'
      ) ?? null;
    const keysDoc = rawKeysDoc ? sanitizeOnboardingInput(rawKeysDoc) : null;
    const phoneUrl = `http://${system.deviceIp}:8080`;
    const kickerText = keysDoc?.kicker?.tv ?? t(locale, 'onboarding.ytKeysDesc');
    const hintText = keysDoc?.hint?.tv ?? t(locale, 'onboarding.secretBlocked');
    const stepItems: StepItem[] = (keysDoc?.steps ?? [])
      .slice(0, 4)
      .map((st, idx) => {
        const done =
          keysDoc !== null && (idx < keysDoc.step || keysDoc.state === 'done');
        const active = keysDoc !== null && idx === keysDoc.step && !done;
        return {
          id: st.id,
          label: st.tv,
          status: done ? 'done' : active ? 'current' : 'todo',
        };
      });
    const checklistItems = keysDoc?.items ?? [];
    const defaultBackdrop =
      theme === 'dark'
        ? AMBIENT_BACKDROP_DARK_URI
        : AMBIENT_BACKDROP_LIGHT_URI;

    return (
      <Box width={TV_WIDTH} height={TV_HEIGHT} overflow="hidden">
        <Box position="absolute" top={0} left={0} width={TV_WIDTH} height={TV_HEIGHT}>
          <ImageBox
            src={defaultBackdrop}
            width={TV_WIDTH}
            height={TV_HEIGHT}
            radius={0}
            resizeMode="cover"
            theme={theme}
          />
        </Box>

        <Box
          width={TV_WIDTH}
          height={TV_HEIGHT}
          padding={SAFE_MARGIN}
          flexDirection="column"
          gap={SPACING.lg}
        >
          <Stack direction="row" align="center" justify="center">
            <AppPillNav
              appName={t(locale, 'youtube.title')}
              brandMark="video-stream"
              items={navItems}
              activeId={activeNavId}
              focusedIndex={focusedNavIndex}
              searchFocused={searchFocused}
              theme={theme}
            />
          </Stack>

          <Stack direction="column" align="center" justify="center" flexGrow={1}>
            <GlassCard
              intensity="elevated"
              theme={theme}
              radius={RADII.xl}
              padding={SPACING.xl}
              style={{ width: 1240 }}
            >
              <Stack direction="row" align="center" justify="space-between" gap={SPACING.xl}>
                <Stack direction="column" gap={SPACING.md} flexGrow={1} flexShrink={1}>
                  <Stack direction="column" gap={SPACING.xs}>
                    <Text role="labelMd" tone="accent" theme={theme} maxLines={1}>
                      {kickerText}
                    </Text>
                    <Text role="displayMd" tone="primary" theme={theme} maxLines={1}>
                      {t(locale, 'youtube.needKeyTitle')}
                    </Text>
                    <Text role="bodyLg" tone="secondary" theme={theme} maxLines={2}>
                      {keysDoc?.title.tv ?? t(locale, 'youtube.needKeySub')}
                    </Text>
                  </Stack>

                  {stepItems.length > 0 ? (
                    <StepList steps={stepItems} theme={theme} />
                  ) : null}

                  {checklistItems.length > 0 ? (
                    <Stack direction="row" align="center" gap={SPACING.sm}>
                      {checklistItems.map((item) => {
                        const isOk = item.s === 'ok';
                        return (
                          <StatusPill
                            key={item.id}
                            label={item.label}
                            tone={isOk ? 'success' : 'neutral'}
                            icon={isOk ? 'check' : 'clock'}
                            theme={theme}
                          />
                        );
                      })}
                    </Stack>
                  ) : null}

                  <Stack direction="row" align="center" gap={SPACING.lg}>
                    <GlassButton
                      label={t(locale, 'onboarding.ytKeysWizard')}
                      icon="settings"
                      variant="primary"
                      focused={isFocused('youtube_empty', 0)}
                      theme={theme}
                    />
                    <Text role="bodyMd" tone="secondary" theme={theme} maxLines={1}>
                      {hintText}
                    </Text>
                  </Stack>
                </Stack>

                <QrPairingCard
                  title={t(locale, 'home.phoneQrTitle')}
                  subtitle={t(locale, 'home.phoneQrHint')}
                  qrValue={phoneUrl}
                  urlLabel={phoneUrl}
                  qrSize={164}
                  theme={theme}
                  style={{ width: 420 }}
                />
              </Stack>
            </GlassCard>
          </Stack>
        </Box>
      </Box>
    );
  }

  const filterItems: FilterPillItem[] = youtubeChips.map((chip) => ({
    id: chip.id,
    label: chip.label,
  }));

  const emptyConfig = (() => {
    switch (youtubeStateCard) {
      case 'sign_in':
        return {
          title: t(locale, 'youtube.signInTitle'),
          subtitle: t(locale, 'youtube.signInSub'),
          actionLabel: t(locale, 'common.signIn'),
        };
      case 'no_channel':
        return {
          title: t(locale, 'youtube.noChannelTitle'),
          subtitle: t(locale, 'youtube.noChannelSub'),
          actionLabel: t(locale, 'common.retry'),
        };
      case 'error':
        return {
          title: t(locale, 'youtube.errorTitle'),
          subtitle: undefined,
          actionLabel: t(locale, 'common.retry'),
        };
      default:
        return {
          title: t(locale, 'youtube.emptyTitle'),
          subtitle: undefined,
          actionLabel: t(locale, 'common.retry'),
        };
    }
  })();

  const hasNonCatalogState =
    !isBusy && youtubeStateCard !== 'none';

  const headerSlot =
    currentFolder || youtubeQuery ? (
      <Stack direction="row" align="center" gap={SPACING.sm}>
        {currentFolder ? (
          <StatusPill
            label={currentFolder.title}
            tone="accent"
            icon="playlists"
            theme={theme}
          />
        ) : null}
        {youtubeQuery ? (
          <StatusPill
            label={`${t(locale, 'common.search')}: ${youtubeQuery}`}
            tone="neutral"
            icon="search"
            theme={theme}
          />
        ) : null}
      </Stack>
    ) : undefined;

  return (
    <TvCatalogTemplate
      appName={t(locale, 'youtube.title')}
      brandMark="video-stream"
      navItems={navItems}
      activeNavId={activeNavId}
      focusedNavIndex={focusedNavIndex}
      searchFocused={searchFocused}
      filters={filterItems}
      activeFilterId={youtubeFilter}
      pendingFilterId={youtubePendingFilter}
      focusedFilterIndex={
        !activeModalOpen && focus.zone === 'youtube_chips' ? focus.index : -1
      }
      tileVariant="video"
      columns={columns}
      items={isBusy || hasNonCatalogState ? [] : visibleItems}
      focusedItemIndex={isBusy || hasNonCatalogState ? -1 : visibleFocusedIndex}
      loading={youtubeLoading}
      settling={youtubeSettling}
      emptyTitle={emptyConfig.title}
      emptySubtitle={emptyConfig.subtitle}
      emptyActionLabel={emptyConfig.actionLabel}
      emptyActionFocused={isFocused('youtube_empty', 0)}
      headerSlot={headerSlot}
      theme={theme}
    />
  );
}
