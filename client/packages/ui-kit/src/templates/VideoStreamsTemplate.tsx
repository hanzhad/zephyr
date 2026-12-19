import type { ReactElement, ReactNode } from 'react';
import { Text, View } from '@tvos/reconciler';
import { Icon, type BrandMarkName } from '../icons/index.js';
import {
  COLORS,
  hexColorToRgbaNumber,
  RADII,
  SAFE_CONTENT_HEIGHT,
  SAFE_MARGIN_H,
  SAFE_MARGIN_V,
  SPACING,
  TV_HEIGHT,
  TV_WIDTH,
  TYPOGRAPHY,
} from '../tokens.js';
import { EmptyState } from '../primitives/EmptyState.js';
import { FilterChipBar, type FilterChipItem } from '../primitives/FilterChipBar.js';
import { FocusFrame } from '../primitives/FocusFrame.js';
import {
  NavigationRail,
  RAIL_COLLAPSED_WIDTH,
  RAIL_EXPANDED_WIDTH,
  type NavigationRailItem,
} from '../primitives/NavigationRail.js';
import { SkeletonGrid } from '../primitives/Skeleton.js';
import { VideoCard } from '../primitives/VideoCard.js';
import {
  type TemplateCardRenderContext,
  type TemplateEmptyState,
  type TemplateHeaderAction,
} from './shared.js';

export interface VideoStreamItem {
  id: string;
  title: string;
  subtitle?: string;
  creator?: string;
  thumbnailUri?: string;
  badgeText?: string;
  isLiveBadge?: boolean;
}

export interface VideoStreamProfile {
  name: string;
  initials?: string;
  avatarColor?: string;
}

export interface VideoStreamStateCardModel {
  title: string;
  subtitle?: string;
  ctaLabel: string;
  ctaFocused?: boolean;
}

export interface VideoStreamsTemplateProps<TItem extends VideoStreamItem = VideoStreamItem> {
  railTitle: string;
  railBrandMark?: BrandMarkName;
  railItems: readonly NavigationRailItem[];
  activeRailId: string;
  focusedRailIndex?: number | null;
  railCollapsed?: boolean;
  railFooterText?: string;

  headerActions?: readonly TemplateHeaderAction[];
  profile?: VideoStreamProfile | null;
  folderBreadcrumb?: string | null;
  focusedHeaderIndex?: number | null;
  statusText?: string;

  chips?: readonly FilterChipItem[];
  activeChipId?: string;
  focusedChipIndex?: number | null;

  items: readonly TItem[];
  focusedItemIndex?: number | null;
  scrollRow?: number;
  miniPlayerActive?: boolean;
  loading?: boolean;
  settling?: boolean;
  loadingText?: string;

  stateCard?: VideoStreamStateCardModel | null;
  emptyState?: TemplateEmptyState;
  accentColor?: number;
  accentSoftColor?: number;

  modalSlot?: ReactNode;
  renderRailFooter?: () => ReactNode;
  renderHeader?: () => ReactNode;
  renderHero?: () => ReactNode;
  renderCard?: (item: TItem, ctx: TemplateCardRenderContext) => ReactNode;
  renderSkeleton?: () => ReactNode;
  renderStateCard?: () => ReactNode;
  renderEmpty?: () => ReactNode;
  renderOverlay?: () => ReactNode;
}

export const VIDEO_STREAMS_RAIL_WIDTH = RAIL_EXPANDED_WIDTH;
export const VIDEO_STREAMS_RAIL_COLLAPSED_WIDTH = RAIL_COLLAPSED_WIDTH;
export const VIDEO_STREAMS_STAGE_WIDTH = 1504;
export const VIDEO_STREAMS_STAGE_COLLAPSED_WIDTH = 1684;

export function getVideoStreamsGridMetrics(
  miniPlayerActive: boolean,
  railCollapsed = false
): {
  cols: number;
  visibleRows: number;
  cardWidth: number;
  cardHeight: number;
  innerCardWidth: number;
  innerCardHeight: number;
  thumbWidth: number;
  thumbHeight: number;
  gap: number;
  rowGap: number;
} {
  if (railCollapsed && !miniPlayerActive) {
    const cols = 4;
    const cardWidth = 403;
    const gap = 24;
    const innerCardWidth = cardWidth - 8; // 395
    const thumbWidth = innerCardWidth;
    const thumbHeight = 222; // exact 16:9
    const innerCardHeight = thumbHeight + 104;
    const cardHeight = innerCardHeight + 8;
    return {
      cols,
      visibleRows: 2,
      cardWidth,
      cardHeight,
      innerCardWidth,
      innerCardHeight,
      thumbWidth,
      thumbHeight,
      gap,
      rowGap: 18,
    };
  }
  const cols = miniPlayerActive ? 3 : 4;
  const cardWidth = miniPlayerActive ? 324 : 358;
  const gap = miniPlayerActive ? 20 : 24;
  const innerCardWidth = cardWidth - 8; // 316 or 350
  const thumbWidth = innerCardWidth;
  const thumbHeight = miniPlayerActive ? 178 : 197; // 16:9
  const innerCardHeight = thumbHeight + 108;
  const cardHeight = innerCardHeight + 8;
  return {
    cols,
    visibleRows: 2,
    cardWidth,
    cardHeight,
    innerCardWidth,
    innerCardHeight,
    thumbWidth,
    thumbHeight,
    gap,
    rowGap: 18,
  };
}

export function VideoStreamsTemplate<TItem extends VideoStreamItem = VideoStreamItem>({
  railTitle,
  railBrandMark,
  railItems,
  activeRailId,
  focusedRailIndex = null,
  railCollapsed = false,
  railFooterText,
  headerActions = [],
  profile,
  folderBreadcrumb,
  focusedHeaderIndex = null,
  statusText,
  chips = [],
  activeChipId = '',
  focusedChipIndex = null,
  items,
  focusedItemIndex = null,
  scrollRow = 0,
  miniPlayerActive = false,
  loading = false,
  settling = false,
  loadingText,
  stateCard = null,
  emptyState,
  accentColor = COLORS.white,
  accentSoftColor = COLORS.accentIceSoft,
  modalSlot,
  renderRailFooter,
  renderHeader,
  renderHero,
  renderCard,
  renderSkeleton,
  renderStateCard,
  renderEmpty,
  renderOverlay,
}: VideoStreamsTemplateProps<TItem>): ReactElement {
  const isFloatingOverlay = railCollapsed && focusedRailIndex !== null;
  const metrics = getVideoStreamsGridMetrics(miniPlayerActive, railCollapsed);
  const stageWidth = railCollapsed
    ? VIDEO_STREAMS_STAGE_COLLAPSED_WIDTH
    : VIDEO_STREAMS_STAGE_WIDTH;
  const showSkeleton = settling || (loading && items.length === 0);
  const maxScrollRow = Math.max(
    0,
    Math.ceil(items.length / metrics.cols) - metrics.visibleRows
  );
  const clampedScrollRow = Math.max(0, Math.min(scrollRow, maxScrollRow));
  const visibleStart = clampedScrollRow * metrics.cols;
  const visibleItems = showSkeleton
    ? []
    : items.slice(visibleStart, visibleStart + metrics.cols * metrics.visibleRows);

  const profileSlotIdx = headerActions.length;
  const breadcrumbSlotIdx = profile ? headerActions.length + 1 : headerActions.length;

  return (
    <View
      style={{
        width: TV_WIDTH,
        height: TV_HEIGHT,
        backgroundColor: COLORS.canvas,
        paddingHorizontal: SAFE_MARGIN_H,
        paddingVertical: SAFE_MARGIN_V,
        flexDirection: 'row',
        gap: SPACING.sectionGap,
      }}
    >
      <NavigationRail
        title={railTitle}
        brandMark={railBrandMark}
        items={railItems}
        activeId={activeRailId}
        focusedIndex={isFloatingOverlay ? null : focusedRailIndex}
        collapsed={railCollapsed}
        width={railCollapsed ? VIDEO_STREAMS_RAIL_COLLAPSED_WIDTH : VIDEO_STREAMS_RAIL_WIDTH}
        accentColor={accentColor}
        accentSoftColor={accentSoftColor}
        footerText={railFooterText}
        renderFooter={renderRailFooter}
      />

      <View
        style={{
          width: stageWidth,
          flexDirection: 'column',
          gap: 14,
        }}
      >
        {/* Header Zone: Scoped Search + Profile Avatar + Folder Breadcrumb + Status */}
        {renderHeader ? (
          renderHeader()
        ) : (
          <View
            style={{
              flexDirection: 'row',
              alignItems: 'center',
              justifyContent: 'space-between',
              height: 52,
              gap: 14,
            }}
          >
            <View style={{ flexDirection: 'row', alignItems: 'center', gap: 12 }}>
              {headerActions.map((action, idx) => {
                const focused = focusedHeaderIndex === idx;
                const bg = action.active ? (action.accentColor ?? accentColor) : COLORS.surface;
                const fg = action.active
                  ? (action.activeTextColor ?? COLORS.textDark)
                  : COLORS.textPrimary;
                return (
                  <FocusFrame key={action.id} focused={focused} borderRadius={RADII.pill} padding={3}>
                    <View
                      style={{
                        height: 44,
                        paddingHorizontal: 18,
                        borderRadius: RADII.pill,
                        backgroundColor: bg,
                        flexDirection: 'row',
                        alignItems: 'center',
                        gap: 8,
                      }}
                    >
                      {action.icon ? <Icon name={action.icon} size={18} color={fg} /> : null}
                      <Text
                        maxLines={1}
                        style={{ ...TYPOGRAPHY.chip, fontSize: 20, color: fg }}
                      >
                        {action.label}
                      </Text>
                    </View>
                  </FocusFrame>
                );
              })}

              {profile ? (
                <FocusFrame focused={focusedHeaderIndex === profileSlotIdx} borderRadius={RADII.pill} padding={3}>
                  <View
                    style={{
                      height: 44,
                      paddingHorizontal: 14,
                      borderRadius: RADII.pill,
                      backgroundColor: COLORS.surface,
                      flexDirection: 'row',
                      alignItems: 'center',
                      gap: 10,
                    }}
                  >
                    <View
                      style={{
                        width: 28,
                        height: 28,
                        borderRadius: 14,
                        backgroundColor: hexColorToRgbaNumber(
                          profile.avatarColor,
                          COLORS.accentIce
                        ),
                        justifyContent: 'center',
                        alignItems: 'center',
                      }}
                    >
                      <Icon name="accounts" size={16} color={COLORS.textDark} />
                    </View>
                    <Text maxLines={1} style={{ ...TYPOGRAPHY.chip, fontSize: 20 }}>
                      {profile.name}
                    </Text>
                  </View>
                </FocusFrame>
              ) : null}

              {folderBreadcrumb ? (
                <FocusFrame focused={focusedHeaderIndex === breadcrumbSlotIdx} borderRadius={RADII.pill} padding={3}>
                  <View
                    style={{
                      height: 44,
                      paddingHorizontal: 16,
                      borderRadius: RADII.pill,
                      backgroundColor: COLORS.surface,
                      flexDirection: 'row',
                      alignItems: 'center',
                      gap: 8,
                    }}
                  >
                    <Icon name="back" size={18} color={COLORS.textPrimary} />
                    <Text maxLines={1} style={{ ...TYPOGRAPHY.meta, fontSize: 20, color: COLORS.textPrimary }}>
                      {folderBreadcrumb}
                    </Text>
                  </View>
                </FocusFrame>
              ) : null}
            </View>

            {statusText ? (
              <Text maxLines={1} style={{ ...TYPOGRAPHY.meta, fontSize: 19 }}>
                {statusText}
              </Text>
            ) : null}
          </View>
        )}

        {renderHero ? renderHero() : null}

        {/* Single-Row Stream Kind Filter Chips */}
        <FilterChipBar
          chips={chips}
          activeId={activeChipId}
          focusedIndex={focusedChipIndex}
          accentColor={accentColor}
          activeTextColor={COLORS.textDark}
        />

        {/* State Card / Skeleton / Empty State / Borderless 16:9 Stream Grid */}
        {stateCard ? (
          renderStateCard ? (
            renderStateCard()
          ) : (
            <EmptyState
              icon="accounts"
              title={stateCard.title}
              subtitle={stateCard.subtitle}
              ctaLabel={stateCard.ctaLabel}
              ctaFocused={stateCard.ctaFocused}
              accentColor={accentColor}
            />
          )
        ) : showSkeleton ? (
          renderSkeleton ? (
            renderSkeleton()
          ) : (
            <SkeletonGrid
              variant="video"
              cols={metrics.cols}
              rows={metrics.visibleRows}
              cardWidth={metrics.cardWidth}
              cardHeight={metrics.cardHeight}
              artHeight={metrics.thumbHeight}
              gap={metrics.gap}
              rowGap={metrics.rowGap}
              caption={loadingText}
            />
          )
        ) : items.length === 0 ? (
          renderEmpty ? (
            renderEmpty()
          ) : (
            <EmptyState
              icon={emptyState?.icon ?? 'film'}
              title={emptyState?.title ?? ''}
              subtitle={emptyState?.subtitle}
              ctaLabel={emptyState?.ctaLabel}
              ctaFocused={emptyState?.ctaFocused}
              accentColor={accentColor}
            />
          )
        ) : (
          <View style={{ flexDirection: 'column', gap: metrics.rowGap }}>
            {[0, 1].map((rowOffset) => {
              const rowSlice = visibleItems.slice(
                rowOffset * metrics.cols,
                rowOffset * metrics.cols + metrics.cols
              );
              if (rowSlice.length === 0) return null;
              return (
                <View key={rowOffset} style={{ flexDirection: 'row', gap: metrics.gap }}>
                  {rowSlice.map((item, colIdx) => {
                    const globalIdx = visibleStart + rowOffset * metrics.cols + colIdx;
                    const focused = focusedItemIndex === globalIdx;

                    if (renderCard) {
                      return (
                        <View key={item.id}>
                          {renderCard(item, {
                            index: globalIdx,
                            focused,
                            width: metrics.cardWidth,
                            height: metrics.cardHeight,
                            artWidth: metrics.thumbWidth,
                            artHeight: metrics.thumbHeight,
                          })}
                        </View>
                      );
                    }

                    return (
                      <VideoCard
                        key={item.id}
                        title={item.title}
                        creator={item.creator ?? item.subtitle}
                        thumbnailUri={item.thumbnailUri}
                        badgeText={item.badgeText}
                        isLiveBadge={item.isLiveBadge}
                        focused={focused}
                        cardWidth={metrics.cardWidth}
                        cardHeight={metrics.cardHeight}
                        thumbWidth={metrics.thumbWidth}
                        thumbHeight={metrics.thumbHeight}
                        accentColor={COLORS.accentSignal}
                      />
                    );
                  })}
                </View>
              );
            })}
          </View>
        )}
      </View>

      {isFloatingOverlay ? (
        <NavigationRail
          title={railTitle}
          brandMark={railBrandMark}
          items={railItems}
          activeId={activeRailId}
          focusedIndex={focusedRailIndex}
          collapsed={false}
          overlay={true}
          width={VIDEO_STREAMS_RAIL_WIDTH}
          accentColor={accentColor}
          accentSoftColor={accentSoftColor}
          footerText={railFooterText}
          renderFooter={renderRailFooter}
          style={{
            top: SAFE_MARGIN_V,
            left: SAFE_MARGIN_H,
            height: SAFE_CONTENT_HEIGHT,
            borderRadius: RADII.xxl,
            paddingHorizontal: 14,
            paddingVertical: 14,
          }}
        />
      ) : null}

      {renderOverlay ? renderOverlay() : null}
      {modalSlot ?? null}
    </View>
  );
}
