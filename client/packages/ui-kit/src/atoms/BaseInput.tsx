import type { ReactElement, ReactNode } from 'react';
import { Text as ReconcilerText, View } from '@tvos/reconciler';
import type { ViewStyle } from '@tvos/protocol';
import {
  getThemePalette,
  MOTION,
  RADII,
  SPACING,
  TYPOGRAPHY,
  type ThemeMode,
} from '../tokens.js';

export interface BaseInputProps {
  value: string;
  placeholder?: string;
  focused?: boolean;
  theme?: ThemeMode;
  height?: number;
  width?: ViewStyle['width'];
  leading?: ReactNode;
  trailing?: ReactNode;
  style?: ViewStyle;
}

/**
 * Zone A0 atomic text input container.
 * Uses >= 2px high-contrast border and visible tinted glass fill (>= 1.25:1 vs canvas).
 */
export function BaseInput({
  value,
  placeholder = '',
  focused = false,
  theme = 'light',
  height = 56,
  width = '100%',
  leading,
  trailing,
  style,
}: BaseInputProps): ReactElement {
  const palette = getThemePalette(theme);
  const hasValue = value.length > 0;

  return (
    <View
      style={{
        width,
        height,
        borderRadius: RADII.full,
        backgroundColor: focused ? palette.glassSolid : palette.inputBg,
        borderWidth: focused ? 3 : 2,
        borderColor: focused ? palette.focusRing : palette.inputBorder,
        paddingHorizontal: SPACING.lg,
        flexDirection: 'row',
        alignItems: 'center',
        justifyContent: 'space-between',
        gap: SPACING.sm,
        transitionMs: MOTION.focusShiftMs,
        ...style,
      }}
    >
      {leading}
      <View style={{ flexGrow: 1, flexShrink: 1 }}>
        <ReconcilerText
          maxLines={1}
          style={{
            ...TYPOGRAPHY.bodyLg,
            color: hasValue ? palette.onSurface : palette.onSurfaceVariant,
          }}
        >
          {hasValue ? value : placeholder}
        </ReconcilerText>
      </View>
      {trailing}
    </View>
  );
}
