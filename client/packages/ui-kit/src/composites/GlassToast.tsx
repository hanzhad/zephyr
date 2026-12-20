import type { ReactElement } from 'react';
import type { ViewStyle } from '@tvos/protocol';
import {
  getThemePalette,
  RADII,
  SPACING,
  type ThemeMode,
} from '../tokens.js';
import { Icon, type IconName } from '../icons/index.js';
import { GlassCard, Stack, Text, type TextTone } from '../atoms/index.js';

export type GlassToastTone = 'info' | 'success' | 'error';

export interface GlassToastProps {
  message: string;
  icon?: IconName;
  tone?: GlassToastTone;
  theme?: ThemeMode;
  style?: ViewStyle;
}

/**
 * Zone A1 floating Spatial Frosted-Glass pill Toast matching TvosUIKit.html.
 */
export function GlassToast({
  message,
  icon,
  tone = 'info',
  theme = 'light',
  style,
}: GlassToastProps): ReactElement {
  const palette = getThemePalette(theme);
  const resolvedIcon: IconName =
    icon ??
    (tone === 'error'
      ? 'error'
      : tone === 'success'
        ? 'bookmarkAdded'
        : 'info');

  const iconColor =
    tone === 'error'
      ? palette.error
      : tone === 'success'
        ? palette.success
        : palette.primary;

  const textTone: TextTone = tone === 'error' ? 'error' : 'primary';

  return (
    <GlassCard
      intensity="base"
      theme={theme}
      radius={RADII.full}
      padding={0}
      paddingHorizontal={SPACING.lg}
      paddingVertical={SPACING.sm}
      style={style}
    >
      <Stack direction="row" align="center" gap={SPACING.sm}>
        <Icon name={resolvedIcon} size={18} color={iconColor} />
        <Text role="labelMd" tone={textTone} theme={theme} maxLines={1}>
          {message}
        </Text>
      </Stack>
    </GlassCard>
  );
}
