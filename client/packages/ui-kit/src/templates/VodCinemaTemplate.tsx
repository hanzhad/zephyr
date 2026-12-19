import type { ReactElement, ReactNode } from 'react';
import { Text, View } from '@tvos/reconciler';
import type { BrandMarkName } from '../icons/index.js';
import {
  COLORS,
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
import { HeroBanner, type HeroBannerAction } from '../primitives/HeroBanner.js';
import {
  NavigationRail,
  RAIL_COLLAPSED_WIDTH,
  RAIL_EXPANDED_WIDTH,
  type NavigationRailItem,
} from '../primitives/NavigationRail.js';
import { PosterCard } from '../primitives/PosterCard.js';
import { SkeletonGrid } from '../primitives/Skeleton.js';
import {
  type TemplateCardRenderContext,
  type TemplateEmptyState,
  type TemplateHeaderAction,
} from './shared.js';

export interface VodCinemaItem {
  id: string;
  title: string;
  subtitle?: string;
  description?: string;
  posterUri?: string;
  bannerUri?: string;
  metaText?: string;
  badgeText?: string;
  isFavourite?: boolean;
}

export interface VodCinemaHeroModel {
  title: string;
  synopsis?: string;
  metaText?: string;
  badgeText?: string;
  imageUri?: string;
  actions?: readonly HeroBannerAction[];
}

export interface VodCinemaTemplateProps<TItem extends VodCinemaItem = VodCinemaItem> {
  railTitle: string;
  railBrandMark?: BrandMarkName;
  railItems: readonly NavigationRailItem[];
  activeRailId: string;
  focusedRailIndex?: number | null;
  railCollapsed?: boolean;
  railFooterText?: string;

  headerActions?: readonly TemplateHeaderAction[];
  focusedHeaderIndex?: number | null;
  countText?: string;

  hero?: VodCinemaHeroModel;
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

  emptyState?: TemplateEmptyState;
  accentColor?: number;
  accentSoftColor?: number;

  modalSlot?: ReactNode;
  renderRailFooter?: () => ReactNode;
  renderHeader?: () => ReactNode;
  renderHero?: () => ReactNode;
  renderCard?: (item: TItem, ctx: TemplateCardRenderContext) => ReactNode;
  renderSkeleton?: () => ReactNode;
  renderEmpty?: () => ReactNode;
  renderOverlay?: () => ReactNode;
}

export const VOD_CINEMA_RAIL_WIDTH = RAIL_EXPANDED_WIDTH;
export const VOD_CINEMA_RAIL_COLLAPSED_WIDTH = RAIL_COLLAPSED_WIDTH;
export const VOD_CINEMA_STAGE_WIDTH = 1504;
export const VOD_CINEMA_STAGE_COLLAPSED_WIDTH = 1684;
export const VOD_CINEMA_HERO_HEIGHT = 240;

export function getVodCinemaGridMetrics(
  miniPlayerActive: boolean,
  railCollapsed = false
): {
  cols: number;
  visibleRows: number;
  cardWidth: number;
  cardHeight: number;
  innerCardWidth: number;
  innerCardHeight: number;
  posterWidth: number;
  posterHeight: number;
  gap: number;
} {
  if (railCollapsed && !miniPlayerActive) {
    const cols = 5;
    const cardWidth = 316;
    const gap = 26;
    const innerCardWidth = cardWidth - 8; // 308
    const posterWidth = innerCardWidth;
    const posterHeight = Math.round((posterWidth * 3) / 2); // 462 (exact 2:3)
    const footerHeight = 68;
    const innerCardHeight = posterHeight + footerHeight;
    const cardHeight = innerCardHeight + 8;
    return {
      cols,
      visibleRows: 1,
      cardWidth,
      cardHeight,
      innerCardWidth,
      innerCardHeight,
      posterWidth,
      posterHeight,
      gap,
    };
  }
  const cols = miniPlayerActive ? 3 : 4;
  const cardWidth = miniPlayerActive ? 324 : 358;
  const gap = miniPlayerActive ? 20 : 24;
  const innerCardWidth = cardWidth - 8; // 316 or 350
  const posterWidth = innerCardWidth;
  const posterHeight = Math.round((posterWidth * 3) / 2); // 474 or 525 (exact 2:3)
  const footerHeight = 68;
  const innerCardHeight = posterHeight + footerHeight;
  const cardHeight = innerCardHeight + 8;
  return {
    cols,
    visibleRows: 1,
    cardWidth,
    cardHeight,
    innerCardWidth,
    innerCardHeight,
    posterWidth,
    posterHeight,
    gap,
  };
}

export function VodCinemaTemplate<TItem extends VodCinemaItem = VodCinemaItem>({
  railTitle,
  railBrandMark,
  railItems,
  activeRailId,
  focusedRailIndex = null,
  railCollapsed = false,
  railFooterText,
  headerActions = [],
  focusedHeaderIndex = null,
  countText,
  hero,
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
  emptyState,
  accentColor = COLORS.white,
  accentSoftColor = COLORS.accentIceSoft,
  modalSlot,
  renderRailFooter,
  renderHeader,
  renderHero,
  renderCard,
  renderSkeleton,
  renderEmpty,
  renderOverlay,
}: VodCinemaTemplateProps<TItem>): ReactElement {
  // CJ-5: When railCollapsed is true, keep the 5-col stage geometry fixed and float the expanded rail as an overlay on focus
  const isFloatingOverlay = railCollapsed && focusedRailIndex !== null;
  const metrics = getVodCinemaGridMetrics(miniPlayerActive, railCollapsed);
  const stageWidth = railCollapsed
    ? VOD_CINEMA_STAGE_COLLAPSED_WIDTH
    : VOD_CINEMA_STAGE_WIDTH;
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
      {/* Inline collapsed icon rail (or inline expanded rail when railCollapsed=false) */}
      <NavigationRail
        title={railTitle}
        brandMark={railBrandMark}
        items={railItems}
        activeId={activeRailId}
        focusedIndex={isFloatingOverlay ? null : focusedRailIndex}
        collapsed={railCollapsed}
        width={railCollapsed ? VOD_CINEMA_RAIL_COLLAPSED_WIDTH : VOD_CINEMA_RAIL_WIDTH}
        accentColor={accentColor}
        accentSoftColor={accentSoftColor}
        footerText={railFooterText}
        renderFooter={renderRailFooter}
      />

      <View
        style={{
          width: stageWidth,
          flexDirection: 'column',
          gap: 12,
        }}
      >
        {/* Header Zone (50px) */}
        {renderHeader ? (
          renderHeader()
        ) : headerActions.length > 0 || countText ? (
          <View
            style={{
              flexDirection: 'row',
              alignItems: 'center',
              justifyContent: 'space-between',
              height: 50,
              gap: 14,
            }}
          >
            <View style={{ flexDirection: 'row', alignItems: 'center', gap: 12 }}>
              {headerActions.map((action, idx) => {
                const focused = focusedHeaderIndex === idx;
                const pillAccent = action.accentColor ?? accentColor;
                const bg = action.active ? pillAccent : COLORS.surface;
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
                        justifyContent: 'center',
                      }}
                    >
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
            </View>

            {countText ? (
              <Text maxLines={1} style={{ ...TYPOGRAPHY.meta, fontSize: 19 }}>
                {countText}
              </Text>
            ) : null}
          </View>
        ) : null}

        {/* Full-Bleed Cinematic Hero Spotlight (CJ-6) */}
        {renderHero ? (
          renderHero()
        ) : hero ? (
          <HeroBanner
            title={hero.title}
            synopsis={hero.synopsis}
            metaText={hero.metaText}
            badgeText={hero.badgeText}
            imageUri={hero.imageUri}
            actions={hero.actions}
            width={stageWidth}
            height={VOD_CINEMA_HERO_HEIGHT}
            settling={settling}
            accentColor={accentColor}
            accentSoftColor={accentSoftColor}
          />
        ) : null}

        {/* Single-Row Genre Chips Zone */}
        <FilterChipBar
          chips={chips}
          activeId={activeChipId}
          focusedIndex={focusedChipIndex}
          accentColor={accentColor}
        />

        {/* Full-Width Borderless 2:3 Poster Showcase (CJ-4) */}
        {showSkeleton ? (
          renderSkeleton ? (
            renderSkeleton()
          ) : (
            <SkeletonGrid
              variant="poster"
              cols={metrics.cols}
              rows={metrics.visibleRows}
              cardWidth={metrics.cardWidth}
              cardHeight={metrics.cardHeight}
              artHeight={metrics.posterHeight}
              gap={metrics.gap}
              caption={loadingText}
            />
          )
        ) : items.length === 0 ? (
          renderEmpty ? (
            renderEmpty()
          ) : (
            <EmptyState
              icon={emptyState?.icon ?? 'movies'}
              title={emptyState?.title ?? ''}
              subtitle={emptyState?.subtitle}
              ctaLabel={emptyState?.ctaLabel}
              ctaFocused={emptyState?.ctaFocused}
              accentColor={accentColor}
            />
          )
        ) : (
          <View style={{ flexDirection: 'row', gap: metrics.gap }}>
            {visibleItems.map((item, colIdx) => {
              const globalIdx = visibleStart + colIdx;
              const focused = focusedItemIndex === globalIdx;

              if (renderCard) {
                return (
                  <View key={item.id}>
                    {renderCard(item, {
                      index: globalIdx,
                      focused,
                      width: metrics.cardWidth,
                      height: metrics.cardHeight,
                      artWidth: metrics.posterWidth,
                      artHeight: metrics.posterHeight,
                    })}
                  </View>
                );
              }

              return (
                <PosterCard
                  key={item.id}
                  title={item.title}
                  metaText={item.metaText ?? item.subtitle}
                  posterUri={item.posterUri}
                  badgeText={item.badgeText}
                  isFavourite={item.isFavourite}
                  focused={focused}
                  cardWidth={metrics.cardWidth}
                  cardHeight={metrics.cardHeight}
                  posterWidth={metrics.posterWidth}
                  posterHeight={metrics.posterHeight}
                />
              );
            })}
          </View>
        )}
      </View>

      {/* Floating expanded overlay rail when rail is focused in collapsed mode (CJ-5) */}
      {isFloatingOverlay ? (
        <NavigationRail
          title={railTitle}
          brandMark={railBrandMark}
          items={railItems}
          activeId={activeRailId}
          focusedIndex={focusedRailIndex}
          collapsed={false}
          overlay={true}
          width={VOD_CINEMA_RAIL_WIDTH}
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
