import type { ReactElement, ReactNode } from 'react';
import { Image, Text, View } from '@tvos/reconciler';
import { Icon, type BrandMarkName } from '../icons/index.js';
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
import { ProgressBar } from '../primitives/ProgressBar.js';
import { computeVerticalListWindow } from '../primitives/SettingsSplitList.js';
import { SkeletonGrid } from '../primitives/Skeleton.js';
import {
  type TemplateCardRenderContext,
  type TemplateEmptyState,
  type TemplateHeaderAction,
} from './shared.js';

export interface TvArchiveProgramRow {
  id: string;
  timeLabel: string;
  title: string;
  status: 'live' | 'archive' | 'future' | 'expired';
  statusLabel?: string;
}

export interface TvArchiveItem {
  id: string;
  title: string;
  channelNumber?: number;
  logoUri?: string;
  programTitle?: string;
  subtitle?: string;
  timeRange?: string;
  progressFraction?: number;
  archiveHours?: number;
  isFavourite?: boolean;
  guideHint?: string;
}

export interface TvArchiveHeroModel {
  title: string;
  subtitle?: string;
  imageUri?: string;
  badgeText?: string;
  badgeActive?: boolean;
  archiveLabel?: string;
  actions?: readonly HeroBannerAction[];
}

export interface TvArchiveTemplateProps<TItem extends TvArchiveItem = TvArchiveItem> {
  railTitle: string;
  railBrandMark?: BrandMarkName;
  railItems: readonly NavigationRailItem[];
  activeRailId: string;
  focusedRailIndex?: number | null;
  railCollapsed?: boolean;
  railFooterText?: string;
  /** 'split' renders the borderless Option C channel-list + EPG schedule layout; defaults to 'split' when epgPrograms is passed, else 'grid' */
  layoutMode?: 'split' | 'grid';
  epgPrograms?: readonly TvArchiveProgramRow[];
  focusedProgramIndex?: number | null;
  epgTitle?: string;
  epgEmptyText?: string;

  headerActions?: readonly TemplateHeaderAction[];
  guideAction?: TemplateHeaderAction;
  focusedHeaderIndex?: number | null;
  countText?: string;

  hero?: TvArchiveHeroModel;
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
  digitOverlay?: string;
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

export const TV_ARCHIVE_RAIL_WIDTH = RAIL_EXPANDED_WIDTH;
export const TV_ARCHIVE_RAIL_COLLAPSED_WIDTH = RAIL_COLLAPSED_WIDTH;
export const TV_ARCHIVE_STAGE_WIDTH = 1504;
export const TV_ARCHIVE_STAGE_COLLAPSED_WIDTH = 1684;
export const TV_ARCHIVE_HERO_HEIGHT = 180;
export const TV_ARCHIVE_CARD_HEIGHT = 228;

export function getTvArchiveGridMetrics(miniPlayerActive: boolean): {
  cols: number;
  visibleRows: number;
  cardWidth: number;
  cardHeight: number;
  gap: number;
  rowGap: number;
} {
  return {
    cols: miniPlayerActive ? 2 : 3,
    visibleRows: 2,
    cardWidth: miniPlayerActive ? 492 : 486,
    cardHeight: TV_ARCHIVE_CARD_HEIGHT,
    gap: miniPlayerActive ? 24 : 23,
    rowGap: 14,
  };
}

export function TvArchiveTemplate<TItem extends TvArchiveItem = TvArchiveItem>({
  railTitle,
  railBrandMark,
  railItems,
  activeRailId,
  focusedRailIndex = null,
  railCollapsed = false,
  railFooterText,
  layoutMode,
  epgPrograms,
  focusedProgramIndex = null,
  epgTitle,
  epgEmptyText,
  headerActions = [],
  guideAction,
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
  digitOverlay,
  accentColor = COLORS.accentIce,
  accentSoftColor = COLORS.accentIceSoft,
  modalSlot,
  renderRailFooter,
  renderHeader,
  renderHero,
  renderCard,
  renderSkeleton,
  renderEmpty,
  renderOverlay,
}: TvArchiveTemplateProps<TItem>): ReactElement {
  const isFloatingOverlay = railCollapsed && focusedRailIndex !== null;
  const effectiveLayout: 'split' | 'grid' =
    layoutMode ?? (epgPrograms !== undefined ? 'split' : 'grid');
  const stageWidth = railCollapsed
    ? TV_ARCHIVE_STAGE_COLLAPSED_WIDTH
    : TV_ARCHIVE_STAGE_WIDTH;
  const metrics = getTvArchiveGridMetrics(miniPlayerActive);
  const showSkeleton = settling || (loading && items.length === 0);
  const allHeaderActions = guideAction ? [...headerActions, guideAction] : headerActions;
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
        backgroundColor: COLORS.canvasAlt,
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
        width={railCollapsed ? TV_ARCHIVE_RAIL_COLLAPSED_WIDTH : TV_ARCHIVE_RAIL_WIDTH}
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
        {/* Header Zone */}
        {renderHeader ? (
          renderHeader()
        ) : allHeaderActions.length > 0 || countText ? (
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
              {allHeaderActions.map((action, idx) => {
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
            </View>

            {countText ? (
              <Text maxLines={1} style={{ ...TYPOGRAPHY.meta, fontSize: 19 }}>
                {countText}
              </Text>
            ) : null}
          </View>
        ) : null}

        {/* Featured Hero Banner (shown above grid in grid mode; integrated into right pane in split mode) */}
        {effectiveLayout === 'grid' ? (
          renderHero ? (
            renderHero()
          ) : hero ? (
            <HeroBanner
              title={hero.title}
              subtitle={hero.subtitle}
              imageUri={hero.imageUri}
              badgeText={hero.badgeText}
              badgeActive={hero.badgeActive}
              secondaryMeta={hero.archiveLabel}
              actions={hero.actions}
              width={stageWidth}
              height={TV_ARCHIVE_HERO_HEIGHT}
              settling={settling}
              accentColor={accentColor}
              accentSoftColor={accentSoftColor}
            />
          ) : null
        ) : null}

        {/* Single-Row Filter Chips (Option C ice-blue active pill) */}
        <FilterChipBar
          chips={chips}
          activeId={activeChipId}
          focusedIndex={focusedChipIndex}
          accentColor={accentColor}
          activeTextColor={COLORS.textDark}
        />

        {/* Borderless Split EPG / Archive Layout (Option C CJ-7) or Grid */}
        {showSkeleton ? (
          renderSkeleton ? (
            renderSkeleton()
          ) : (
            <SkeletonGrid
              variant="epg-row"
              cols={effectiveLayout === 'split' ? 2 : metrics.cols}
              rows={effectiveLayout === 'split' ? 3 : 2}
              cardWidth={
                effectiveLayout === 'split'
                  ? Math.floor((stageWidth - 24) / 2)
                  : metrics.cardWidth
              }
              cardHeight={effectiveLayout === 'split' ? 140 : metrics.cardHeight}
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
              icon={emptyState?.icon ?? 'tv'}
              title={emptyState?.title ?? ''}
              subtitle={emptyState?.subtitle}
              ctaLabel={emptyState?.ctaLabel}
              ctaFocused={emptyState?.ctaFocused}
              accentColor={accentColor}
            />
          )
        ) : effectiveLayout === 'split' ? (
          (() => {
            const leftColWidth = miniPlayerActive ? 460 : 540;
            const channelAnchor = focusedItemIndex ?? 0;
            const chWin = computeVerticalListWindow(items.length, channelAnchor, 7);
            const splitChannels = items.slice(chWin.start, chWin.end);
            const progList = epgPrograms ?? [];
            const progWin = computeVerticalListWindow(
              progList.length,
              focusedProgramIndex ?? 0,
              6
            );
            const splitPrograms = progList.slice(progWin.start, progWin.end);

            return (
              <View style={{ flexDirection: 'row', gap: 28, flexGrow: 1 }}>
                {/* Left Borderless Channel List (Option C: #A8C7FA active pill, clean spacing) */}
                <View style={{ width: leftColWidth, gap: 8 }}>
                  {splitChannels.map((item, offset) => {
                    const globalIdx = chWin.start + offset;
                    const focused = focusedItemIndex === globalIdx;
                    const frac =
                      typeof item.progressFraction === 'number'
                        ? Math.max(0, Math.min(1, item.progressFraction))
                        : 0;
                    const channelLabel =
                      item.channelNumber !== undefined
                        ? `${item.channelNumber}. ${item.title}`
                        : item.title;
                    const rowBg = focused ? accentColor : COLORS.transparent;
                    const titleColor = focused ? COLORS.textDark : COLORS.textPrimary;
                    const subColor = focused ? COLORS.textDark : COLORS.textMuted;

                    return (
                      <FocusFrame
                        key={item.id}
                        focused={focused}
                        borderRadius={RADII.lg}
                        padding={3}
                        style={{ width: leftColWidth }}
                      >
                        <View
                          style={{
                            width: leftColWidth - 6,
                            height: 88,
                            backgroundColor: rowBg,
                            borderRadius: RADII.lg,
                            paddingHorizontal: 14,
                            paddingVertical: 10,
                            justifyContent: 'space-between',
                          }}
                        >
                          <View style={{ flexDirection: 'row', alignItems: 'center', gap: 12 }}>
                            <View
                              style={{
                                width: 60,
                                height: 38,
                                borderRadius: RADII.xs,
                                backgroundColor: focused ? COLORS.canvasAlt : COLORS.surface,
                                overflow: 'hidden',
                                justifyContent: 'center',
                                alignItems: 'center',
                              }}
                            >
                              {item.logoUri ? (
                                <Image
                                  src={item.logoUri}
                                  resizeMode="contain"
                                  style={{ width: 54, height: 32 }}
                                />
                              ) : (
                                <Icon name="tv" size={20} color={COLORS.textMuted} />
                              )}
                            </View>
                            <View style={{ flexGrow: 1, gap: 2 }}>
                              <Text
                                maxLines={1}
                                style={{
                                  ...TYPOGRAPHY.cardTitle,
                                  fontSize: 21,
                                  color: titleColor,
                                }}
                              >
                                {channelLabel}
                              </Text>
                              <Text
                                maxLines={1}
                                style={{
                                  ...TYPOGRAPHY.meta,
                                  fontSize: 17,
                                  color: subColor,
                                }}
                              >
                                {item.programTitle ?? item.subtitle ?? ''}
                              </Text>
                            </View>
                            {item.archiveHours && item.archiveHours > 0 ? (
                              <Text
                                maxLines={1}
                                style={{
                                  ...TYPOGRAPHY.meta,
                                  fontSize: 17,
                                  fontWeight: 700,
                                  color: focused ? COLORS.textDark : accentColor,
                                }}
                              >
                                {item.archiveHours}h
                              </Text>
                            ) : null}
                          </View>
                          <ProgressBar
                            width={leftColWidth - 34}
                            height={4}
                            fraction={frac}
                            fillColor={focused ? COLORS.textDark : accentColor}
                            trackColor={focused ? 0x0b0d1133 : COLORS.progressTrack}
                            minFillWidth={frac > 0 ? 8 : 0}
                          />
                        </View>
                      </FocusFrame>
                    );
                  })}
                </View>

                {/* Right Live Preview + Borderless EPG / Archive Schedule */}
                <View style={{ flexGrow: 1, gap: 14 }}>
                  {renderHero ? (
                    renderHero()
                  ) : hero ? (
                    <HeroBanner
                      title={hero.title}
                      subtitle={hero.subtitle}
                      imageUri={hero.imageUri}
                      badgeText={hero.badgeText}
                      badgeActive={hero.badgeActive}
                      secondaryMeta={hero.archiveLabel}
                      actions={hero.actions}
                      height={196}
                      settling={settling}
                      accentColor={accentColor}
                      accentSoftColor={accentSoftColor}
                    />
                  ) : null}

                  <View
                    style={{
                      flexGrow: 1,
                      backgroundColor: COLORS.surface,
                      borderRadius: RADII.xxl,
                      padding: 20,
                      gap: 10,
                    }}
                  >
                    {epgTitle ? (
                      <View style={{ flexDirection: 'row', alignItems: 'center', gap: 10 }}>
                        <Icon name="guide" size={20} color={accentColor} />
                        <Text
                          maxLines={1}
                          style={{ ...TYPOGRAPHY.cardTitle, fontSize: 22, color: accentColor }}
                        >
                          {epgTitle}
                        </Text>
                      </View>
                    ) : null}

                    {splitPrograms.length === 0 ? (
                      <View
                        style={{
                          flexGrow: 1,
                          justifyContent: 'center',
                          alignItems: 'center',
                        }}
                      >
                        <Text maxLines={1} style={TYPOGRAPHY.meta}>
                          {epgEmptyText ?? emptyState?.title ?? ''}
                        </Text>
                      </View>
                    ) : (
                      <View style={{ gap: 6 }}>
                        {splitPrograms.map((prog, pIdx) => {
                          const realIdx = progWin.start + pIdx;
                          const focused = focusedProgramIndex === realIdx;
                          const dimmed = prog.status === 'expired' || prog.status === 'future';
                          return (
                            <FocusFrame
                              key={prog.id}
                              focused={focused}
                              borderRadius={RADII.md}
                              padding={3}
                            >
                              <View
                                style={{
                                  height: 54,
                                  paddingHorizontal: 16,
                                  borderRadius: RADII.md,
                                  backgroundColor:
                                    prog.status === 'live'
                                      ? accentSoftColor
                                      : focused
                                        ? COLORS.surfaceHover
                                        : COLORS.transparent,
                                  opacity: dimmed ? 0.52 : 1,
                                  flexDirection: 'row',
                                  alignItems: 'center',
                                  justifyContent: 'space-between',
                                  gap: 14,
                                }}
                              >
                                <View
                                  style={{
                                    flexDirection: 'row',
                                    alignItems: 'center',
                                    gap: 14,
                                    flexGrow: 1,
                                  }}
                                >
                                  <Text
                                    maxLines={1}
                                    style={{
                                      ...TYPOGRAPHY.cardTitle,
                                      fontSize: 19,
                                      width: 78,
                                      color:
                                        prog.status === 'live' ? accentColor : COLORS.textMuted,
                                    }}
                                  >
                                    {prog.timeLabel}
                                  </Text>
                                  <Text
                                    maxLines={1}
                                    style={{
                                      ...TYPOGRAPHY.cardTitle,
                                      fontSize: 21,
                                      flexGrow: 1,
                                    }}
                                  >
                                    {prog.title}
                                  </Text>
                                </View>
                                {prog.statusLabel ? (
                                  <View style={{ flexDirection: 'row', alignItems: 'center', gap: 6 }}>
                                    {prog.status === 'live' ? (
                                      <View
                                        style={{
                                          width: 8,
                                          height: 8,
                                          borderRadius: 4,
                                          backgroundColor: COLORS.accentSignal,
                                        }}
                                      />
                                    ) : null}
                                    <Text
                                      maxLines={1}
                                      style={{
                                        ...TYPOGRAPHY.meta,
                                        fontSize: 17,
                                        fontWeight: 700,
                                        color:
                                          prog.status === 'live'
                                            ? COLORS.textPrimary
                                            : prog.status === 'archive'
                                              ? accentColor
                                              : COLORS.textDim,
                                      }}
                                    >
                                      {prog.statusLabel}
                                    </Text>
                                  </View>
                                ) : null}
                              </View>
                            </FocusFrame>
                          );
                        })}
                      </View>
                    )}
                  </View>
                </View>
              </View>
            );
          })()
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
                    const innerW = metrics.cardWidth - 8;
                    const innerH = metrics.cardHeight - 8;

                    if (renderCard) {
                      return (
                        <View key={item.id}>
                          {renderCard(item, {
                            index: globalIdx,
                            focused,
                            width: metrics.cardWidth,
                            height: metrics.cardHeight,
                            artWidth: 88,
                            artHeight: 54,
                          })}
                        </View>
                      );
                    }

                    const frac =
                      typeof item.progressFraction === 'number'
                        ? Math.max(0, Math.min(1, item.progressFraction))
                        : 0;
                    const channelLabel =
                      item.channelNumber !== undefined
                        ? `${item.channelNumber}. ${item.title}`
                        : item.title;

                    return (
                      <FocusFrame
                        key={item.id}
                        focused={focused}
                        borderRadius={RADII.xl}
                        style={{ width: metrics.cardWidth }}
                      >
                        <View
                          style={{
                            width: innerW,
                            height: innerH,
                            backgroundColor: focused ? COLORS.surfaceHover : COLORS.surface,
                            borderRadius: RADII.xl,
                            padding: 14,
                            justifyContent: 'space-between',
                          }}
                        >
                          <View
                            style={{
                              flexDirection: 'row',
                              alignItems: 'center',
                              justifyContent: 'space-between',
                              gap: 12,
                            }}
                          >
                            <View
                              style={{
                                flexDirection: 'row',
                                alignItems: 'center',
                                gap: 12,
                                flexGrow: 1,
                              }}
                            >
                              <View
                                style={{
                                  width: 84,
                                  height: 52,
                                  borderRadius: RADII.sm,
                                  backgroundColor: COLORS.canvasAlt,
                                  overflow: 'hidden',
                                  justifyContent: 'center',
                                  alignItems: 'center',
                                }}
                              >
                                {item.logoUri ? (
                                  <Image
                                    src={item.logoUri}
                                    resizeMode="contain"
                                    style={{ width: 76, height: 44 }}
                                  />
                                ) : (
                                  <Icon name="tv" size={24} color={COLORS.textMuted} />
                                )}
                              </View>
                              <Text
                                maxLines={1}
                                style={{
                                  ...TYPOGRAPHY.cardTitle,
                                  fontSize: 22,
                                  flexGrow: 1,
                                }}
                              >
                                {channelLabel}
                              </Text>
                            </View>

                            {item.archiveHours && item.archiveHours > 0 ? (
                              <View
                                style={{
                                  height: 28,
                                  paddingHorizontal: 10,
                                  borderRadius: RADII.xs,
                                  backgroundColor: accentSoftColor,
                                  justifyContent: 'center',
                                }}
                              >
                                <Text
                                  maxLines={1}
                                  style={{
                                    ...TYPOGRAPHY.meta,
                                    fontSize: 17,
                                    fontWeight: 700,
                                    color: accentColor,
                                  }}
                                >
                                  {item.archiveHours}h
                                </Text>
                              </View>
                            ) : null}
                          </View>

                          <View style={{ gap: 4 }}>
                            <Text
                              maxLines={1}
                              style={{ ...TYPOGRAPHY.cardTitle, fontSize: 22 }}
                            >
                              {item.programTitle ?? item.subtitle ?? item.title}
                            </Text>
                            <Text maxLines={1} style={{ ...TYPOGRAPHY.meta, fontSize: 19 }}>
                              {item.timeRange ?? item.subtitle ?? ''}
                            </Text>
                          </View>

                          <View style={{ gap: 8 }}>
                            <ProgressBar
                              width={innerW - 28}
                              height={5}
                              fraction={frac}
                              fillColor={accentColor}
                              minFillWidth={frac > 0 ? 8 : 0}
                            />
                            <View
                              style={{
                                flexDirection: 'row',
                                justifyContent: 'space-between',
                                alignItems: 'center',
                                height: 24,
                              }}
                            >
                              <Text
                                maxLines={1}
                                style={{
                                  ...TYPOGRAPHY.meta,
                                  fontSize: 17,
                                  color: focused ? accentColor : COLORS.textDim,
                                }}
                              >
                                {focused && item.guideHint ? item.guideHint : ''}
                              </Text>
                              {item.isFavourite ? (
                                <Icon name="starFilled" size={18} color={COLORS.accentGold} />
                              ) : null}
                            </View>
                          </View>
                        </View>
                      </FocusFrame>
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
          width={TV_ARCHIVE_RAIL_WIDTH}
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

      {digitOverlay ? (
        <View
          style={{
            position: 'absolute',
            top: SAFE_MARGIN_V,
            right: SAFE_MARGIN_H,
            backgroundColor: COLORS.elevatedBright,
            borderRadius: 18,
            paddingHorizontal: 28,
            paddingVertical: 14,
            borderWidth: 2,
            borderColor: accentColor,
          }}
        >
          <Text maxLines={1} style={{ ...TYPOGRAPHY.heroTitle, color: accentColor }}>
            {digitOverlay}
          </Text>
        </View>
      ) : null}

      {renderOverlay ? renderOverlay() : null}
      {modalSlot ?? null}
    </View>
  );
}
