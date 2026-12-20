import type { ReactElement, ReactNode } from 'react';
import { View } from '@tvos/reconciler';
import type { ViewStyle } from '@tvos/protocol';
import { getThemePalette, RADII, SPACING, type ThemeMode } from '../tokens.js';

export type GlassIntensity = 'base' | 'tonal' | 'elevated' | 'focused' | 'solid';

export interface GlassCardProps {
  intensity?: GlassIntensity;
  theme?: ThemeMode;
  radius?: number;
  padding?: number;
  paddingHorizontal?: number;
  paddingVertical?: number;
  specularRim?: boolean;
  style?: ViewStyle;
  children?: ReactNode;
}

/**
 * Zone A0 Spatial Frosted-Glass container matching DESIGN.md & TvosUIKit.html.
 * Uses luminous translucent glass fills + delicate 2px specular top/edge highlight (never 1px dark splitters).
 */
export function GlassCard({
  intensity = 'base',
  theme = 'light',
  radius = RADII.xl,
  padding = SPACING.md,
  paddingHorizontal,
  paddingVertical,
  specularRim = true,
  style,
  children,
}: GlassCardProps): ReactElement {
  const palette = getThemePalette(theme);

  const backgroundColor =
    intensity === 'solid'
      ? palette.glassSolid
      : intensity === 'focused'
        ? palette.glassFocused
        : intensity === 'elevated'
          ? palette.glassElevated
          : intensity === 'tonal'
            ? palette.glassTonal
            : palette.glassBase;

  return (
    <View
      style={{
        backgroundColor,
        borderRadius: radius,
        ...(specularRim
          ? {
              borderWidth: 2,
              borderColor: palette.glassSpecular,
            }
          : undefined),
        padding,
        ...(paddingHorizontal !== undefined ? { paddingHorizontal } : undefined),
        ...(paddingVertical !== undefined ? { paddingVertical } : undefined),
        ...style,
      }}
    >
      {children}
    </View>
  );
}
