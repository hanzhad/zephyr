import type { ReactElement, ReactNode } from 'react';
import {
  AMBIENT_BACKDROP_DARK_URI,
  AMBIENT_BACKDROP_LIGHT_URI,
  SAFE_MARGIN,
  SPACING,
  TV_HEIGHT,
  TV_WIDTH,
  type ThemeMode,
} from '../tokens.js';
import type { BrandMarkName, IconName } from '../icons/index.js';
import { Box, ImageBox, Stack } from '../atoms/index.js';
import {
  AppPillNav,
  EmptyState,
  FilterPills,
  GlassSkeletonGrid,
  GlassToast,
  PosterTile,
  VideoTile,
  type AppPillNavItem,
  type FilterPillItem,
  type GlassToastTone,
} from '../composites/index.js';

export interface CatalogItem {
  id: string;
  title: string;
  subtitle?: string;
  imageUri?: string;
  badge?: string;
  durationLabel?: string;
  isLive?: boolean;
  progress?: number;
}

export interface TvCatalogTemplateProps {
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
  /** 'poster' = 2:3 5-col grid; 'video' = 16:9 4-col grid */
  tileVariant?: 'poster' | 'video';
  columns?: number;
  items: readonly CatalogItem[];
  focusedItemIndex?: number;
  loading?: boolean;
  settling?: boolean;
  emptyTitle?: string;
  emptySubtitle?: string;
  emptyActionLabel?: string;
  emptyActionFocused?: boolean;
  backdropUri?: string;
  headerSlot?: ReactNode;
  toast?: { message: string; tone?: GlassToastTone; icon?: IconName } | null;
  miniPlayerSlot?: ReactNode;
  theme?: ThemeMode;
}

/**
 * Zone A1 Zero-Sidebar Spatial Catalog Template (VOD Posters 2:3 & Video Streams 16:9).
 * Enforces:
 * - Zero sidebar chrome (top AppPillNav + single-row FilterPills only)
 * - Skeletons with zero <Image> mounts while settling || (loading && items.length === 0)
 * - EmptyState gated strictly on !loading && !settling && items.length === 0
 * - Focus-only captions on PosterTile / VideoTile
 */
export function TvCatalogTemplate({
  appName,
  appIcon = 'movies',
  brandMark,
  navItems,
  activeNavId,
  focusedNavIndex = -1,
  searchFocused = false,
  filters,
  activeFilterId = '',
  pendingFilterId = null,
  focusedFilterIndex = -1,
  tileVariant = 'poster',
  columns,
  items,
  focusedItemIndex = -1,
  loading = false,
  settling = false,
  emptyTitle = 'Nothing here yet',
  emptySubtitle = 'Try choosing another category or search term.',
  emptyActionLabel,
  emptyActionFocused = false,
  backdropUri,
  headerSlot,
  toast,
  miniPlayerSlot,
  theme = 'light',
}: TvCatalogTemplateProps): ReactElement {
  const defaultBackdrop =
    theme === 'dark' ? AMBIENT_BACKDROP_DARK_URI : AMBIENT_BACKDROP_LIGHT_URI;
  const resolvedCols = columns ?? (tileVariant === 'poster' ? 5 : 4);
  const tileWidth = tileVariant === 'poster' ? 320 : 416;
  const showSkeleton = settling || (loading && items.length === 0);
  const showEmpty = !loading && !settling && items.length === 0;

  const rows: CatalogItem[][] = [];
  if (!showSkeleton && !showEmpty) {
    for (let i = 0; i < items.length; i += resolvedCols) {
      rows.push(items.slice(i, i + resolvedCols));
    }
  }

  return (
    <Box width={TV_WIDTH} height={TV_HEIGHT} overflow="hidden">
      {!settling ? (
        <Box position="absolute" top={0} left={0} width={TV_WIDTH} height={TV_HEIGHT}>
          <ImageBox
            src={backdropUri ?? defaultBackdrop}
            width={TV_WIDTH}
            height={TV_HEIGHT}
            radius={0}
            resizeMode="cover"
            theme={theme}
          />
        </Box>
      ) : null}

      <Box
        width={TV_WIDTH}
        height={TV_HEIGHT}
        padding={SAFE_MARGIN}
        flexDirection="column"
        gap={SPACING.lg}
      >
        <Stack direction="row" align="center" justify="center">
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
        </Stack>

        {filters && filters.length > 0 ? (
          <Stack direction="row" align="center" justify="flex-start">
            <FilterPills
              items={filters}
              activeId={activeFilterId}
              pendingId={pendingFilterId}
              focusedIndex={focusedFilterIndex}
              theme={theme}
            />
          </Stack>
        ) : null}

        {headerSlot}

        {showSkeleton ? (
          <GlassSkeletonGrid
            columns={resolvedCols}
            rows={2}
            aspect={tileVariant}
            tileWidth={tileWidth}
            gap={SPACING.lg}
            theme={theme}
          />
        ) : showEmpty ? (
          <Stack direction="column" align="center" justify="center" flexGrow={1}>
            <EmptyState
              title={emptyTitle}
              subtitle={emptySubtitle}
              icon={tileVariant === 'poster' ? 'movies' : 'film'}
              actionLabel={emptyActionLabel}
              actionFocused={emptyActionFocused}
              theme={theme}
            />
          </Stack>
        ) : (
          <Stack direction="column" gap={SPACING.lg}>
            {rows.map((rowItems, rowIdx) => (
              <Stack key={`cat-row-${rowIdx}`} direction="row" gap={SPACING.lg}>
                {rowItems.map((item, colIdx) => {
                  const globalIdx = rowIdx * resolvedCols + colIdx;
                  const isFocused = globalIdx === focusedItemIndex;
                  return tileVariant === 'poster' ? (
                    <PosterTile
                      key={item.id}
                      title={item.title}
                      subtitle={item.subtitle}
                      posterUri={item.imageUri}
                      badge={item.badge}
                      progress={item.progress}
                      focused={isFocused}
                      width={tileWidth}
                      theme={theme}
                    />
                  ) : (
                    <VideoTile
                      key={item.id}
                      title={item.title}
                      subtitle={item.subtitle}
                      thumbnailUri={item.imageUri}
                      durationLabel={item.durationLabel}
                      isLive={item.isLive}
                      progress={item.progress}
                      focused={isFocused}
                      width={tileWidth}
                      theme={theme}
                    />
                  );
                })}
              </Stack>
            ))}
          </Stack>
        )}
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

      {miniPlayerSlot}
    </Box>
  );
}
