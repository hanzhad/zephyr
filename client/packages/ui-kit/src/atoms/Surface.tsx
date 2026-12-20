import type { ReactElement, ReactNode } from 'react';
import { View } from '@tvos/reconciler';
import type { ViewStyle } from '@tvos/protocol';
import { COLORS, getThemePalette, RADII, type ThemeMode } from '../tokens.js';

export type SurfaceLevel =
  | 'transparent'
  | 'canvas'
  | 'low'
  | 'container'
  | 'high'
  | 'floating'
  | 'solid'
  | 'scrim'
  | 'primary'
  | 'error'
  | 'live';

export interface SurfaceProps {
  level?: SurfaceLevel;
  theme?: ThemeMode;
  radius?: number;
  padding?: number;
  paddingHorizontal?: number;
  paddingVertical?: number;
  style?: ViewStyle;
  children?: ReactNode;
}

/**
 * Zone A0 tonal elevation surface atom.
 * Maps semantic elevation tiers to DESIGN.md surface fills without 1px wireframe dividers.
 */
export function Surface({
  level = 'container',
  theme = 'light',
  radius = RADII.lg,
  padding,
  paddingHorizontal,
  paddingVertical,
  style,
  children,
}: SurfaceProps): ReactElement {
  const palette = getThemePalette(theme);

  const backgroundColor =
    level === 'transparent'
      ? COLORS.transparent
      : level === 'canvas'
        ? palette.background
        : level === 'low'
          ? palette.surfaceContainerLow
          : level === 'container'
            ? palette.surfaceContainer
            : level === 'high'
              ? palette.surfaceContainerHigh
              : level === 'floating'
                ? palette.glassBase
                : level === 'solid'
                  ? palette.glassSolid
                  : level === 'scrim'
                    ? palette.scrim
                    : level === 'primary'
                      ? palette.primary
                      : level === 'error'
                        ? palette.errorContainer
                        : palette.liveBadge;

  return (
    <View
      style={{
        backgroundColor,
        borderRadius: radius,
        ...(padding !== undefined ? { padding } : undefined),
        ...(paddingHorizontal !== undefined ? { paddingHorizontal } : undefined),
        ...(paddingVertical !== undefined ? { paddingVertical } : undefined),
        ...style,
      }}
    >
      {children}
    </View>
  );
}
