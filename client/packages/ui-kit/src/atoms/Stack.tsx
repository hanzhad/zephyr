import type { ReactElement, ReactNode } from 'react';
import { View } from '@tvos/reconciler';
import type { ViewStyle } from '@tvos/protocol';
import { SPACING } from '../tokens.js';

export interface StackProps {
  direction?: 'row' | 'column';
  gap?: number;
  align?: ViewStyle['alignItems'];
  justify?: ViewStyle['justifyContent'];
  padding?: number;
  paddingHorizontal?: number;
  paddingVertical?: number;
  flexGrow?: number;
  flexShrink?: number;
  width?: ViewStyle['width'];
  height?: ViewStyle['height'];
  style?: ViewStyle;
  children?: ReactNode;
}

/**
 * Zone A0 flex stack atom (single-axis row or column layout).
 */
export function Stack({
  direction = 'column',
  gap = SPACING.sm,
  align,
  justify,
  padding,
  paddingHorizontal,
  paddingVertical,
  flexGrow,
  flexShrink,
  width,
  height,
  style,
  children,
}: StackProps): ReactElement {
  return (
    <View
      style={{
        flexDirection: direction,
        gap,
        ...(align !== undefined ? { alignItems: align } : undefined),
        ...(justify !== undefined ? { justifyContent: justify } : undefined),
        ...(padding !== undefined ? { padding } : undefined),
        ...(paddingHorizontal !== undefined ? { paddingHorizontal } : undefined),
        ...(paddingVertical !== undefined ? { paddingVertical } : undefined),
        ...(flexGrow !== undefined ? { flexGrow } : undefined),
        ...(flexShrink !== undefined ? { flexShrink } : undefined),
        ...(width !== undefined ? { width } : undefined),
        ...(height !== undefined ? { height } : undefined),
        ...style,
      }}
    >
      {children}
    </View>
  );
}
