import type { ReactElement } from 'react';
import { View } from '@tvos/reconciler';
import type { ViewStyle } from '@tvos/protocol';
import { getThemePalette, RADII, type ThemeMode } from '../tokens.js';

export type StatusDotTone =
  | 'live'
  | 'accent'
  | 'success'
  | 'warning'
  | 'error'
  | 'muted';

export interface StatusDotProps {
  tone?: StatusDotTone;
  size?: number;
  theme?: ThemeMode;
  style?: ViewStyle;
}

/**
 * Zone A0 circular status indicator dot.
 */
export function StatusDot({
  tone = 'accent',
  size = 10,
  theme = 'light',
  style,
}: StatusDotProps): ReactElement {
  const palette = getThemePalette(theme);

  const backgroundColor =
    tone === 'live'
      ? palette.liveBadge
      : tone === 'success'
        ? palette.success
        : tone === 'warning'
          ? palette.warning
          : tone === 'error'
            ? palette.error
            : tone === 'muted'
              ? palette.outline
              : palette.primary;

  return (
    <View
      style={{
        width: size,
        height: size,
        borderRadius: RADII.full,
        backgroundColor,
        ...style,
      }}
    />
  );
}
