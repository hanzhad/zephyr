import type { ReactElement } from 'react';
import { View } from '@tvos/reconciler';
import type { ViewStyle } from '@tvos/protocol';
import { COLORS } from '../tokens.js';

export interface ProgressBarProps {
  width: number;
  height?: number;
  fraction: number;
  fillColor?: number;
  trackColor?: number;
  borderRadius?: number;
  minFillWidth?: number;
  style?: ViewStyle;
}

export function ProgressBar({
  width,
  height = 4,
  fraction,
  fillColor = COLORS.progressFill,
  trackColor = COLORS.progressTrack,
  borderRadius = Math.ceil(height / 2),
  minFillWidth = 0,
  style,
}: ProgressBarProps): ReactElement {
  const safeWidth = Math.max(0, width);
  const clamped = Number.isFinite(fraction)
    ? Math.max(0, Math.min(1, fraction))
    : 0;
  const rawFill = Math.round(safeWidth * clamped);
  const fillWidth =
    clamped <= 0
      ? 0
      : Math.min(safeWidth, Math.max(minFillWidth, rawFill));

  return (
    <View
      style={{
        width: safeWidth,
        height,
        borderRadius,
        backgroundColor: trackColor,
        overflow: 'hidden',
        ...style,
      }}
    >
      {fillWidth > 0 ? (
        <View
          style={{
            width: fillWidth,
            height,
            borderRadius,
            backgroundColor: fillColor,
          }}
        />
      ) : null}
    </View>
  );
}
