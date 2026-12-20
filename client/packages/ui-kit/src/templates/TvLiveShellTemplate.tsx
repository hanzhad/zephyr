import type { ReactElement, ReactNode } from 'react';
import {
  SAFE_MARGIN,
  SPACING,
  TV_HEIGHT,
  TV_WIDTH,
  type ThemeMode,
} from '../tokens.js';
import type { BrandMarkName, IconName } from '../icons/index.js';
import { Box, Stack } from '../atoms/index.js';
import {
  AppPillNav,
  ChannelListRow,
  EmptyState,
  FilterPills,
  GlassDrillCard,
  GlassSkeletonRow,
  GlassToast,
  StatusPill,
  TimelineScrubber,
  type AppPillNavItem,
  type FilterPillItem,
  type GlassToastTone,
  type TimelineTick,
} from '../composites/index.js';

export interface LiveChannelItem {
  id: string;
  title: string;
  channelNumber?: number;
  logoUri?: string;
  icon?: IconName;
  programTitle?: string;
  timeRange?: string;
  progress?: number;
  hasArchive?: boolean;
}

export interface ArchiveProgramItem {
  id: string;
  title: string;
  timeRange: string;
  playable?: boolean;
}

export interface TvLiveShellTemplateProps {
  appName: string;
  appIcon?: IconName;
  brandMark?: BrandMarkName;
  navItems: readonly AppPillNavItem[];
  activeNavId: string;
  focusedNavIndex?: number;
  searchFocused?: boolean;
  filters?: readonly FilterPillItem[];
  activeFilterId?: string;
  pendingFilterId?: string | null;
  focusedFilterIndex?: number;
  channels: readonly LiveChannelItem[];
  activeChannelId?: string;
  focusedChannelIndex?: number;
  /** Optional in-card flip for Catch-Up Archive */
  archiveFlip?: {
    channelTitle: string;
    subtitle?: string;
    backLabel?: string;
    backFocused?: boolean;
    programs: readonly ArchiveProgramItem[];
    focusedProgramIndex?: number;
  } | null;
  loading?: boolean;
  settling?: boolean;
  emptyTitle?: string;
  emptySubtitle?: string;
  digitOverlay?: string | null;
  scrubber?: {
    progress: number;
    elapsedLabel: string;
    durationLabel: string;
    paused?: boolean;
    playPauseFocused?: boolean;
    scrubberFocused?: boolean;
    isLive?: boolean;
    ticks?: readonly TimelineTick[];
  } | null;
  toast?: { message: string; tone?: GlassToastTone; icon?: IconName } | null;
  backdropSlot?: ReactNode;
  theme?: ThemeMode;
}

/**
 * Zone A1 Zero-Sidebar Live TV Shell Template matching DESIGN.md & TvosUIKit.html.
 * Floats top AppPillNav + left-third 390px GlassDrillCard over transparent edge-to-edge video,
 * leaving the right 60% of the 1920x1080 canvas completely open.
 */
export function TvLiveShellTemplate({
  appName,
  appIcon = 'tv',
  brandMark,
  navItems,
  activeNavId,
  focusedNavIndex = -1,
  searchFocused = false,
  filters,
  activeFilterId = '',
  pendingFilterId = null,
  focusedFilterIndex = -1,
  channels,
  activeChannelId,
  focusedChannelIndex = -1,
  archiveFlip = null,
  loading = false,
  settling = false,
  emptyTitle = 'No channels available',
  emptySubtitle = 'Try switching category filters.',
  digitOverlay,
  scrubber,
  toast,
  backdropSlot,
  theme = 'light',
}: TvLiveShellTemplateProps): ReactElement {
  const showSkeleton = settling || (loading && channels.length === 0);
  const showEmpty = !loading && !settling && !archiveFlip && channels.length === 0;

  return (
    <Box width={TV_WIDTH} height={TV_HEIGHT} overflow="hidden">
      {backdropSlot}

      <Box
        width={TV_WIDTH}
        height={TV_HEIGHT}
        padding={SAFE_MARGIN}
        flexDirection="column"
        justifyContent="space-between"
      >
        {/* Top Centered AppPillNav */}
        <Stack direction="row" align="center" justify="space-between">
          <Box width={200} height={1} />
          <AppPillNav
            appName={appName}
            appIcon={appIcon}
            brandMark={brandMark}
            items={navItems}
            activeId={activeNavId}
            focusedIndex={focusedNavIndex}
            searchFocused={searchFocused}
            theme={theme}
          />
          <Stack direction="row" align="center" justify="flex-end" width={200}>
            {digitOverlay ? (
              <StatusPill label={digitOverlay} tone="accent" mono theme={theme} />
            ) : null}
          </Stack>
        </Stack>

        {/* Left-third 390px Floating GlassDrillCard (right 60% remains open for live video) */}
        <Stack direction="row" align="flex-start" justify="flex-start" flexGrow={1}>
          <Box paddingVertical={SPACING.md}>
            <GlassDrillCard
              width={390}
              flippedTitle={archiveFlip?.channelTitle}
              flippedSubtitle={archiveFlip?.subtitle}
              backLabel={archiveFlip?.backLabel}
              backFocused={archiveFlip?.backFocused}
              header={
                !archiveFlip && filters && filters.length > 0 ? (
                  <FilterPills
                    items={filters}
                    activeId={activeFilterId}
                    pendingId={pendingFilterId}
                    focusedIndex={focusedFilterIndex}
                    compact
                    theme={theme}
                  />
                ) : undefined
              }
              theme={theme}
            >
              {showSkeleton ? (
                <Stack direction="column" gap={SPACING.sm}>
                  <GlassSkeletonRow width={358} theme={theme} />
                  <GlassSkeletonRow width={358} theme={theme} />
                  <GlassSkeletonRow width={358} theme={theme} />
                  <GlassSkeletonRow width={358} theme={theme} />
                </Stack>
              ) : showEmpty ? (
                <EmptyState
                  title={emptyTitle}
                  subtitle={emptySubtitle}
                  icon="tv"
                  theme={theme}
                  style={{ width: 358 }}
                />
              ) : archiveFlip ? (
                archiveFlip.programs.map((prog, idx) => (
                  <ChannelListRow
                    key={prog.id}
                    title={prog.title}
                    timeRange={prog.timeRange}
                    mode="archive"
                    focused={idx === (archiveFlip.focusedProgramIndex ?? -1)}
                    hasArchive={prog.playable !== false}
                    theme={theme}
                  />
                ))
              ) : (
                channels.map((ch, idx) => (
                  <ChannelListRow
                    key={ch.id}
                    title={ch.title}
                    channelNumber={ch.channelNumber}
                    logoUri={ch.logoUri}
                    icon={ch.icon}
                    programTitle={ch.programTitle}
                    timeRange={ch.timeRange}
                    progress={ch.progress}
                    active={ch.id === activeChannelId}
                    focused={idx === focusedChannelIndex}
                    hasArchive={ch.hasArchive}
                    theme={theme}
                  />
                ))
              )}
            </GlassDrillCard>
          </Box>
        </Stack>

        {/* Bottom Scrubber */}
        <Stack direction="row" align="center" justify="center">
          {scrubber ? (
            <TimelineScrubber
              progress={scrubber.progress}
              elapsedLabel={scrubber.elapsedLabel}
              durationLabel={scrubber.durationLabel}
              paused={scrubber.paused}
              playPauseFocused={scrubber.playPauseFocused}
              scrubberFocused={scrubber.scrubberFocused}
              isLive={scrubber.isLive}
              ticks={scrubber.ticks}
              theme={theme}
            />
          ) : (
            <Box height={1} />
          )}
        </Stack>
      </Box>

      {toast ? (
        <Box position="absolute" top={SAFE_MARGIN} right={SAFE_MARGIN}>
          <GlassToast
            message={toast.message}
            tone={toast.tone}
            icon={toast.icon}
            theme={theme}
          />
        </Box>
      ) : null}
    </Box>
  );
}
