import type { ReactElement } from 'react';
import type { ViewStyle } from '@tvos/protocol';
import {
  getThemePalette,
  RADII,
  type ThemeMode,
} from '../tokens.js';
import { Icon, type IconName } from '../icons/index.js';
import { BaseButton, type ButtonVariant } from '../atoms/index.js';

export interface GlassButtonProps {
  label?: string;
  icon?: IconName;
  trailingIcon?: IconName;
  variant?: ButtonVariant;
  focused?: boolean;
  disabled?: boolean;
  theme?: ThemeMode;
  height?: number;
  width?: ViewStyle['width'];
  radius?: number;
  style?: ViewStyle;
}

/**
 * Zone A1 Spatial Frosted-Glass button matching TvosUIKit.html.
 * Supports primary (max 1 per viewport), tonal (55% frosted glass), secondary, ghost, icon, and destructive variants.
 */
export function GlassButton({
  label,
  icon,
  trailingIcon,
  variant = 'tonal',
  focused = false,
  disabled = false,
  theme = 'light',
  height = 48,
  width,
  radius = RADII.full,
  style,
}: GlassButtonProps): ReactElement {
  const palette = getThemePalette(theme);

  const iconColor =
    variant === 'primary'
      ? focused
        ? palette.onPrimary
        : palette.onSurface
      : variant === 'destructive'
        ? focused
          ? palette.onError
          : palette.onErrorContainer
        : focused
          ? palette.primary
          : palette.onSurface;

  const iconSize = variant === 'icon' ? 22 : 20;

  return (
    <BaseButton
      label={label}
      variant={variant}
      focused={focused}
      disabled={disabled}
      theme={theme}
      height={height}
      width={width}
      radius={radius}
      leading={icon ? <Icon name={icon} size={iconSize} color={iconColor} /> : undefined}
      trailing={
        trailingIcon ? (
          <Icon name={trailingIcon} size={iconSize} color={iconColor} />
        ) : undefined
      }
      style={style}
    />
  );
}

export { GlassButton as Button };
export type { ButtonVariant };
