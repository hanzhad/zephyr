import type { ReactElement } from 'react';
import type { ViewStyle } from '@tvos/protocol';
import {
  getThemePalette,
  RADII,
  SPACING,
  type ThemeMode,
} from '../tokens.js';
import { Box, GlassCard, Stack } from '../atoms/index.js';

export interface GlassSkeletonRowProps {
  width?: ViewStyle['width'];
  theme?: ThemeMode;
  style?: ViewStyle;
}

/**
 * Zone A1 frosted-glass skeleton row matching TvosUIKit.html.
 * Renders ZERO <Image> nodes (safe during settle-to-render).
 */
export function GlassSkeletonRow({
  width = 390,
  theme = 'light',
  style,
}: GlassSkeletonRowProps): ReactElement {
  const palette = getThemePalette(theme);

  return (
    <GlassCard
      intensity="tonal"
      theme={theme}
      radius={RADII.xl}
      padding={SPACING.md}
      style={{
        width,
        ...style,
      }}
    >
      <Stack direction="row" align="center" gap={SPACING.md}>
        <Box
          width={44}
          height={44}
          borderRadius={RADII.md}
          backgroundColor={palette.glassSkeletonPulse}
        />
        <Stack direction="column" gap={SPACING.sm} flexGrow={1} flexShrink={1}>
          <Box
            width="75%"
            height={12}
            borderRadius={RADII.full}
            backgroundColor={palette.glassSkeletonPulse}
          />
          <Box
            width="50%"
            height={10}
            borderRadius={RADII.full}
            backgroundColor={palette.glassSkeletonBase}
          />
        </Stack>
      </Stack>
    </GlassCard>
  );
}

export interface GlassSkeletonGridProps {
  columns?: number;
  rows?: number;
  aspect?: 'poster' | 'video';
  tileWidth?: number;
  gap?: number;
  theme?: ThemeMode;
  style?: ViewStyle;
}

/**
 * Zone A1 frosted-glass skeleton grid for VOD/Video loading and settling windows.
 * Renders ZERO <Image> nodes.
 */
export function GlassSkeletonGrid({
  columns = 5,
  rows = 2,
  aspect = 'poster',
  tileWidth,
  gap = SPACING.lg,
  theme = 'light',
  style,
}: GlassSkeletonGridProps): ReactElement {
  const palette = getThemePalette(theme);
  const resolvedWidth = tileWidth ?? (aspect === 'poster' ? 240 : 360);
  const resolvedHeight =
    aspect === 'poster'
      ? Math.round(resolvedWidth * 1.5)
      : Math.round((resolvedWidth * 9) / 16);

  const rowIndexes = Array.from({ length: rows }, (_, i) => i);
  const colIndexes = Array.from({ length: columns }, (_, i) => i);

  return (
    <Stack direction="column" gap={gap} style={style}>
      {rowIndexes.map((r) => (
        <Stack key={`skel-r-${r}`} direction="row" gap={gap}>
          {colIndexes.map((c) => (
            <Box
              key={`skel-${r}-${c}`}
              width={resolvedWidth}
              height={resolvedHeight}
              borderRadius={RADII.lg}
              backgroundColor={
                (r + c) % 2 === 0
                  ? palette.glassSkeletonBase
                  : palette.glassSkeletonPulse
              }
            />
          ))}
        </Stack>
      ))}
    </Stack>
  );
}

export interface GlassSkeletonHeroProps {
  width?: ViewStyle['width'];
  height?: number;
  theme?: ThemeMode;
  style?: ViewStyle;
}

/**
 * Zone A1 frosted-glass skeleton hero placeholder. Zero <Image> mounts.
 */
export function GlassSkeletonHero({
  width = '100%',
  height = 200,
  theme = 'light',
  style,
}: GlassSkeletonHeroProps): ReactElement {
  const palette = getThemePalette(theme);

  return (
    <GlassCard
      intensity="tonal"
      theme={theme}
      radius={RADII.xl}
      padding={SPACING.xl}
      style={{
        width,
        height,
        justifyContent: 'flex-end',
        ...style,
      }}
    >
      <Stack direction="column" gap={SPACING.sm}>
        <Box
          width={320}
          height={24}
          borderRadius={RADII.full}
          backgroundColor={palette.glassSkeletonPulse}
        />
        <Box
          width={520}
          height={14}
          borderRadius={RADII.full}
          backgroundColor={palette.glassSkeletonBase}
        />
      </Stack>
    </GlassCard>
  );
}
