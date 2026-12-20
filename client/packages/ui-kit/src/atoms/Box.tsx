import type { ReactElement, ReactNode } from 'react';
import { View } from '@tvos/reconciler';
import type { ViewStyle } from '@tvos/protocol';

export interface BoxProps {
  style?: ViewStyle;
  width?: ViewStyle['width'];
  height?: ViewStyle['height'];
  position?: ViewStyle['position'];
  top?: number;
  left?: number;
  right?: number;
  bottom?: number;
  padding?: number;
  paddingHorizontal?: number;
  paddingVertical?: number;
  flexGrow?: number;
  flexShrink?: number;
  alignItems?: ViewStyle['alignItems'];
  justifyContent?: ViewStyle['justifyContent'];
  flexDirection?: ViewStyle['flexDirection'];
  gap?: number;
  borderRadius?: number;
  overflow?: ViewStyle['overflow'];
  opacity?: number;
  backgroundColor?: number;
  children?: ReactNode;
}

/**
 * Zone A0 atomic layout container wrapping @tvos/reconciler <View>.
 */
export function Box({
  style,
  width,
  height,
  position,
  top,
  left,
  right,
  bottom,
  padding,
  paddingHorizontal,
  paddingVertical,
  flexGrow,
  flexShrink,
  alignItems,
  justifyContent,
  flexDirection,
  gap,
  borderRadius,
  overflow,
  opacity,
  backgroundColor,
  children,
}: BoxProps): ReactElement {
  const mergedStyle: ViewStyle = {
    ...(width !== undefined ? { width } : undefined),
    ...(height !== undefined ? { height } : undefined),
    ...(position !== undefined ? { position } : undefined),
    ...(top !== undefined ? { top } : undefined),
    ...(left !== undefined ? { left } : undefined),
    ...(right !== undefined ? { right } : undefined),
    ...(bottom !== undefined ? { bottom } : undefined),
    ...(padding !== undefined ? { padding } : undefined),
    ...(paddingHorizontal !== undefined ? { paddingHorizontal } : undefined),
    ...(paddingVertical !== undefined ? { paddingVertical } : undefined),
    ...(flexGrow !== undefined ? { flexGrow } : undefined),
    ...(flexShrink !== undefined ? { flexShrink } : undefined),
    ...(alignItems !== undefined ? { alignItems } : undefined),
    ...(justifyContent !== undefined ? { justifyContent } : undefined),
    ...(flexDirection !== undefined ? { flexDirection } : undefined),
    ...(gap !== undefined ? { gap } : undefined),
    ...(borderRadius !== undefined ? { borderRadius } : undefined),
    ...(overflow !== undefined ? { overflow } : undefined),
    ...(opacity !== undefined ? { opacity } : undefined),
    ...(backgroundColor !== undefined ? { backgroundColor } : undefined),
    ...style,
  };

  return <View style={mergedStyle}>{children}</View>;
}
