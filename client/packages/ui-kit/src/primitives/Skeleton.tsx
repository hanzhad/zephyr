import type { ReactElement } from 'react';
import { Text, View } from '@tvos/reconciler';
import { COLORS, RADII, TYPOGRAPHY } from '../tokens.js';

export type SkeletonVariant = 'poster' | 'video' | 'epg-row';

export interface SkeletonHeroProps {
  width?: number;
  height?: number;
}

export function SkeletonHero({ width, height = 220 }: SkeletonHeroProps): ReactElement {
  return (
    <View
      style={{
        ...(width !== undefined ? { width } : {}),
        height,
        borderRadius: RADII.xl,
        backgroundColor: COLORS.skeletonBase,
        paddingHorizontal: 28,
        paddingVertical: 20,
        justifyContent: 'center',
        gap: 12,
      }}
    >
      <View
        style={{
          width: 140,
          height: 22,
          borderRadius: RADII.pill,
          backgroundColor: COLORS.skeletonShimmer,
        }}
      />
      <View
        style={{
          width: 460,
          height: 36,
          borderRadius: RADII.sm,
          backgroundColor: COLORS.skeletonShimmer,
        }}
      />
      <View
        style={{
          width: 620,
          height: 20,
          borderRadius: RADII.xs,
          backgroundColor: COLORS.skeletonShimmer,
        }}
      />
      <View style={{ flexDirection: 'row', gap: 12, paddingVertical: 4 }}>
        <View
          style={{
            width: 140,
            height: 42,
            borderRadius: RADII.pill,
            backgroundColor: COLORS.skeletonShimmer,
          }}
        />
        <View
          style={{
            width: 120,
            height: 42,
            borderRadius: RADII.pill,
            backgroundColor: COLORS.skeletonShimmer,
          }}
        />
      </View>
    </View>
  );
}

export interface SkeletonCardProps {
  variant: SkeletonVariant;
  width: number;
  height: number;
  artHeight?: number;
}

/**
 * Layout-matched skeleton placeholder mounting ZERO <Image> nodes (CJ-10).
 * Poster & video variants match the borderless cards (rounded art plate + clean bars below).
 */
export function SkeletonCard({
  variant,
  width,
  height,
  artHeight,
}: SkeletonCardProps): ReactElement {
  if (variant === 'epg-row') {
    return (
      <View
        style={{
          width,
          height,
          backgroundColor: COLORS.skeletonBase,
          borderRadius: RADII.lg,
          padding: 16,
          justifyContent: 'space-between',
        }}
      >
        <View style={{ flexDirection: 'row', alignItems: 'center', gap: 12 }}>
          <View
            style={{
              width: 64,
              height: 40,
              borderRadius: RADII.sm,
              backgroundColor: COLORS.skeletonShimmer,
            }}
          />
          <View
            style={{
              width: Math.max(80, Math.round(width * 0.48)),
              height: 22,
              borderRadius: RADII.xs,
              backgroundColor: COLORS.skeletonShimmer,
            }}
          />
        </View>
        <View
          style={{
            width: Math.max(80, Math.round(width * 0.72)),
            height: 18,
            borderRadius: RADII.xs,
            backgroundColor: COLORS.skeletonShimmer,
          }}
        />
        <View
          style={{
            width: Math.max(60, width - 36),
            height: 5,
            borderRadius: RADII.xs,
            backgroundColor: COLORS.skeletonShimmer,
          }}
        />
      </View>
    );
  }

  const innerWidth = Math.max(40, width - 8);
  const resolvedArtHeight =
    artHeight ?? (variant === 'poster' ? Math.max(120, height - 88) : Math.max(96, height - 92));

  return (
    <View
      style={{
        width,
        height,
        padding: 4,
        gap: 10,
        overflow: 'hidden',
      }}
    >
      <View
        style={{
          width: innerWidth,
          height: resolvedArtHeight,
          borderRadius: RADII.xl,
          backgroundColor: COLORS.skeletonBase,
        }}
      />
      <View
        style={{
          width: Math.round(innerWidth * 0.76),
          height: 20,
          borderRadius: RADII.xs,
          backgroundColor: COLORS.skeletonShimmer,
        }}
      />
      <View
        style={{
          width: Math.round(innerWidth * 0.48),
          height: 16,
          borderRadius: RADII.xs,
          backgroundColor: COLORS.skeletonBase,
        }}
      />
    </View>
  );
}

export interface SkeletonGridProps {
  variant: SkeletonVariant;
  cols: number;
  rows: number;
  cardWidth: number;
  cardHeight: number;
  artHeight?: number;
  gap?: number;
  rowGap?: number;
  caption?: string;
}

export function SkeletonGrid({
  variant,
  cols,
  rows,
  cardWidth,
  cardHeight,
  artHeight,
  gap = 20,
  rowGap = 14,
  caption,
}: SkeletonGridProps): ReactElement {
  const safeCols = Math.max(1, cols);
  const safeRows = Math.max(1, rows);

  return (
    <View style={{ flexDirection: 'column', gap: 10 }}>
      {caption ? (
        <Text maxLines={1} style={{ ...TYPOGRAPHY.meta, color: COLORS.textMuted }}>
          {caption}
        </Text>
      ) : null}
      <View style={{ flexDirection: 'column', gap: rowGap }}>
        {Array.from({ length: safeRows }, (_, rowIdx) => (
          <View
            key={`skel_row_${variant}_${rowIdx}`}
            style={{ flexDirection: 'row', gap }}
          >
            {Array.from({ length: safeCols }, (_, colIdx) => (
              <SkeletonCard
                key={`skel_cell_${variant}_${rowIdx}_${colIdx}`}
                variant={variant}
                width={cardWidth}
                height={cardHeight}
                artHeight={artHeight}
              />
            ))}
          </View>
        ))}
      </View>
    </View>
  );
}
