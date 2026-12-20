import type { ReactElement, ReactNode } from 'react';
import { View } from '@tvos/reconciler';
import type { ViewStyle } from '@tvos/protocol';
import {
  getThemePalette,
  RADII,
  SPACING,
  TV_HEIGHT,
  TV_WIDTH,
  type ThemeMode,
} from '../tokens.js';

export interface PopoverSurfaceProps {
  theme?: ThemeMode;
  width?: number;
  height?: number;
  radius?: number;
  padding?: number;
  align?: 'center' | 'right' | 'left';
  scrim?: boolean;
  style?: ViewStyle;
  children?: ReactNode;
}

/**
 * Zone A0 floating overlay + scrim surface atom.
 * Composed by Zone A1 GlassModal and SettingsList for consistent scrim and elevation.
 */
export function PopoverSurface({
  theme = 'light',
  width = 860,
  height,
  radius = RADII.xl,
  padding = SPACING.xl,
  align = 'center',
  scrim = true,
  style,
  children,
}: PopoverSurfaceProps): ReactElement {
  const palette = getThemePalette(theme);

  const justifyContent =
    align === 'right'
      ? 'flex-end'
      : align === 'left'
        ? 'flex-start'
        : 'center';

  return (
    <View
      style={{
        position: 'absolute',
        top: 0,
        left: 0,
        width: TV_WIDTH,
        height: TV_HEIGHT,
        backgroundColor: scrim ? palette.scrim : palette.glassBackdrop,
        flexDirection: 'row',
        alignItems: 'center',
        justifyContent,
        paddingHorizontal: SPACING.safeMargin,
      }}
    >
      <View
        style={{
          width,
          ...(height !== undefined ? { height } : undefined),
          borderRadius: radius,
          backgroundColor: palette.glassElevated,
          borderWidth: 2,
          borderColor: palette.glassSpecular,
          padding,
          flexDirection: 'column',
          gap: SPACING.md,
          ...style,
        }}
      >
        {children}
      </View>
    </View>
  );
}
