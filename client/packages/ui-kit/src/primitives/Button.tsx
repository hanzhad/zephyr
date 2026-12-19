import type { ReactElement } from 'react';
import { Text, View } from '@tvos/reconciler';
import type { ViewStyle } from '@tvos/protocol';
import { Icon, type IconName } from '../icons/index.js';
import { COLORS, RADII, TYPOGRAPHY } from '../tokens.js';
import { FocusFrame } from './FocusFrame.js';

export type ButtonVariant = 'primary' | 'secondary' | 'ghost' | 'destructive';
export type ButtonSize = 'sm' | 'md' | 'lg';

export interface ButtonProps {
  /** Action-verb label (e.g. "Watch", "From start", "Sign out", "Reset filter") */
  label: string;
  variant?: ButtonVariant;
  size?: ButtonSize;
  icon?: IconName;
  focused?: boolean;
  disabled?: boolean;
  loading?: boolean;
  /** Override primary fill (defaults to crisp white #FFFFFF for Option A; pass COLORS.accentIce for Option C) */
  accentColor?: number;
  ringColor?: number;
  width?: number;
  style?: ViewStyle;
}

const SIZE_METRICS: Record<ButtonSize, { height: number; padH: number; fontSize: number; iconSize: number; radius: number }> = {
  sm: { height: 42, padH: 16, fontSize: 19, iconSize: 18, radius: RADII.pill },
  md: { height: 50, padH: 22, fontSize: 21, iconSize: 20, radius: RADII.pill },
  lg: { height: 56, padH: 28, fontSize: 23, iconSize: 22, radius: RADII.pill },
};

export function Button({
  label,
  variant = 'primary',
  size = 'md',
  icon,
  focused = false,
  disabled = false,
  loading = false,
  accentColor = COLORS.white,
  ringColor = COLORS.focusRing,
  width,
  style,
}: ButtonProps): ReactElement {
  const m = SIZE_METRICS[size];
  const effectiveFocused = focused && !disabled;

  let bgColor: number = COLORS.elevated;
  let fgColor: number = COLORS.textPrimary;

  if (variant === 'primary') {
    bgColor = accentColor;
    fgColor = COLORS.textDark;
  } else if (variant === 'secondary') {
    bgColor = effectiveFocused ? COLORS.elevatedBright : COLORS.elevated;
    fgColor = COLORS.textPrimary;
  } else if (variant === 'ghost') {
    bgColor = effectiveFocused ? COLORS.surfaceHover : COLORS.transparent;
    fgColor = COLORS.textPrimary;
  } else if (variant === 'destructive') {
    bgColor = COLORS.destructive;
    fgColor = COLORS.white;
  }

  return (
    <FocusFrame
      focused={effectiveFocused}
      borderRadius={m.radius}
      accentColor={ringColor}
      padding={3}
      ringWidth={3}
      focusScale={1.03}
      style={{
        ...(width !== undefined ? { width } : {}),
        opacity: disabled ? 0.45 : 1,
        ...style,
      }}
    >
      <View
        style={{
          ...(width !== undefined ? { width: Math.max(0, width - 6) } : {}),
          height: m.height,
          paddingHorizontal: m.padH,
          borderRadius: m.radius,
          backgroundColor: bgColor,
          flexDirection: 'row',
          alignItems: 'center',
          justifyContent: 'center',
          gap: 10,
        }}
      >
        {icon && !loading ? (
          <Icon name={icon} size={m.iconSize} color={fgColor} />
        ) : null}
        <Text
          maxLines={1}
          style={{
            ...TYPOGRAPHY.chip,
            fontSize: m.fontSize,
            color: fgColor,
          }}
        >
          {loading ? `${label}…` : label}
        </Text>
      </View>
    </FocusFrame>
  );
}
