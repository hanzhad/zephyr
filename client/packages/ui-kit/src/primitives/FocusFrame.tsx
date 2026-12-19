import type { ReactElement, ReactNode } from 'react';
import { View } from '@tvos/reconciler';
import type { ViewStyle } from '@tvos/protocol';
import { COLORS, FOCUS_TRANSITION_MS, RADII } from '../tokens.js';

export interface FocusFrameProps {
  focused: boolean;
  borderRadius?: number;
  accentColor?: number;
  padding?: number;
  focusScale?: number;
  ringWidth?: number;
  style?: ViewStyle;
  innerStyle?: ViewStyle;
  children?: ReactNode;
}

export function FocusFrame({
  focused,
  borderRadius = RADII.lg,
  accentColor = COLORS.focusRing,
  padding = 4,
  focusScale = 1.04,
  ringWidth = 3,
  style,
  innerStyle,
  children,
}: FocusFrameProps): ReactElement {
  return (
    <View
      style={{
        ...style,
        padding,
        borderRadius: borderRadius + padding,
        borderWidth: focused ? ringWidth : 0,
        borderColor: focused ? accentColor : COLORS.transparent,
        scale: focused ? focusScale : 1.0,
        opacity: focused ? 1.0 : 0.94,
        transitionMs: FOCUS_TRANSITION_MS,
      }}
    >
      <View
        style={{
          borderRadius,
          overflow: 'hidden',
          ...innerStyle,
        }}
      >
        {children}
      </View>
    </View>
  );
}
