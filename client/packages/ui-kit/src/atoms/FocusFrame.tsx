import type { ReactElement, ReactNode } from 'react';
import { View } from '@tvos/reconciler';
import type { ViewStyle } from '@tvos/protocol';
import {
  COLORS,
  getThemePalette,
  MOTION,
  RADII,
  type ThemeMode,
} from '../tokens.js';

export interface FocusFrameProps {
  focused: boolean;
  radius?: number;
  theme?: ThemeMode;
  ringColor?: number;
  scale?: number;
  unfocusedOpacity?: number;
  style?: ViewStyle;
  children?: ReactNode;
}

/**
 * Zone A0 deterministic single-ring D-Pad focus halo.
 * Matches DESIGN.md: crisp alpine-blue ring (light) or ice-blue ring (dark),
 * subtle scale lift (1.03), and 120ms focus-shift transition.
 */
export function FocusFrame({
  focused,
  radius = RADII.lg,
  theme = 'light',
  ringColor,
  scale = 1.03,
  unfocusedOpacity = 0.96,
  style,
  children,
}: FocusFrameProps): ReactElement {
  const palette = getThemePalette(theme);
  const resolvedRing = ringColor ?? palette.focusRing;

  return (
    <View
      style={{
        ...style,
        borderRadius: radius,
        borderWidth: focused ? 3 : 0,
        borderColor: focused ? resolvedRing : COLORS.transparent,
        scale: focused ? scale : 1.0,
        opacity: focused ? 1.0 : unfocusedOpacity,
        transitionMs: MOTION.focusShiftMs,
      }}
    >
      {children}
    </View>
  );
}
