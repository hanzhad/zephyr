import type { ReactElement, ReactNode } from 'react';
import { Text as ReconcilerText, View } from '@tvos/reconciler';
import type { ViewStyle } from '@tvos/protocol';
import {
  COLORS,
  getThemePalette,
  MOTION,
  RADII,
  SPACING,
  TYPOGRAPHY,
  type ThemeMode,
} from '../tokens.js';

export type ButtonVariant =
  | 'primary'
  | 'tonal'
  | 'secondary'
  | 'ghost'
  | 'icon'
  | 'destructive';

export interface BaseButtonProps {
  label?: string;
  variant?: ButtonVariant;
  focused?: boolean;
  disabled?: boolean;
  theme?: ThemeMode;
  height?: number;
  width?: ViewStyle['width'];
  paddingHorizontal?: number;
  radius?: number;
  leading?: ReactNode;
  trailing?: ReactNode;
  style?: ViewStyle;
  children?: ReactNode;
}

/**
 * Zone A0 atomic button surface.
 * Encodes DESIGN.md CTA hierarchy:
 * - primary: solid luminous white (light) / primary pill (dark) with prominent weight (max 1 per viewport)
 * - tonal: 55% frosted glass with specular rim
 * - secondary: subtle container pill
 * - ghost: transparent resting, light glass on focus
 * - icon: circular frosted icon button
 * - destructive: semantic error fill (only for destructive/failed states)
 */
export function BaseButton({
  label,
  variant = 'tonal',
  focused = false,
  disabled = false,
  theme = 'light',
  height = 48,
  width,
  paddingHorizontal,
  radius = RADII.full,
  leading,
  trailing,
  style,
  children,
}: BaseButtonProps): ReactElement {
  const palette = getThemePalette(theme);

  const isIcon = variant === 'icon';
  const resolvedPaddingH =
    paddingHorizontal ?? (isIcon ? 0 : variant === 'ghost' ? SPACING.md : SPACING.lg);
  const resolvedWidth = width ?? (isIcon ? height : undefined);

  let backgroundColor: number;
  let textColor: number;
  let borderWidth = 0;
  let borderColor: number = COLORS.transparent;

  if (variant === 'primary') {
    backgroundColor = focused ? palette.primary : palette.glassSolid;
    textColor = focused ? palette.onPrimary : palette.onSurface;
  } else if (variant === 'destructive') {
    backgroundColor = focused ? palette.error : palette.errorContainer;
    textColor = focused ? palette.onError : palette.onErrorContainer;
  } else if (variant === 'tonal' || variant === 'icon') {
    backgroundColor = focused ? palette.glassSolid : palette.glassBase;
    textColor = focused ? palette.primary : palette.onSurface;
    if (!focused) {
      borderWidth = 2;
      borderColor = palette.glassSpecular;
    }
  } else if (variant === 'secondary') {
    backgroundColor = focused ? palette.glassFocused : palette.glassTonal;
    textColor = focused ? palette.onSurface : palette.onSurfaceVariant;
  } else {
    // ghost
    backgroundColor = focused ? palette.glassBase : COLORS.transparent;
    textColor = focused ? palette.primary : palette.onSurface;
  }

  if (focused) {
    borderWidth = 3;
    borderColor = variant === 'destructive' ? palette.error : palette.focusRing;
  }

  return (
    <View
      style={{
        height,
        ...(resolvedWidth !== undefined ? { width: resolvedWidth } : undefined),
        paddingHorizontal: resolvedPaddingH,
        borderRadius: radius,
        backgroundColor,
        borderWidth,
        borderColor,
        flexDirection: 'row',
        alignItems: 'center',
        justifyContent: 'center',
        gap: SPACING.sm,
        opacity: disabled ? 0.45 : 1.0,
        scale: focused && !disabled ? 1.04 : 1.0,
        transitionMs: MOTION.focusShiftMs,
        ...style,
      }}
    >
      {leading}
      {label !== undefined && label.length > 0 ? (
        <ReconcilerText
          maxLines={1}
          style={{
            ...TYPOGRAPHY.labelLg,
            color: textColor,
          }}
        >
          {label}
        </ReconcilerText>
      ) : null}
      {children}
      {trailing}
    </View>
  );
}
