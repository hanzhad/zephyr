import type { ReactElement } from 'react';
import type { ViewStyle } from '@tvos/protocol';
import {
  getThemePalette,
  RADII,
  SPACING,
  type ThemeMode,
} from '../tokens.js';
import { Icon, type IconName } from '../icons/index.js';
import { GlassCard, Stack, Surface, Text } from '../atoms/index.js';

export interface KeycapHintProps {
  keyLabel: string;
  actionLabel: string;
  icon?: IconName;
  theme?: ThemeMode;
  style?: ViewStyle;
}

/**
 * Zone A1 D-Pad / remote keycap hint pill for 10-foot footer guidance.
 */
export function KeycapHint({
  keyLabel,
  actionLabel,
  icon,
  theme = 'light',
  style,
}: KeycapHintProps): ReactElement {
  const palette = getThemePalette(theme);

  return (
    <GlassCard
      intensity="base"
      theme={theme}
      radius={RADII.full}
      padding={0}
      paddingHorizontal={SPACING.md}
      paddingVertical={SPACING.xs}
      style={style}
    >
      <Stack direction="row" align="center" gap={SPACING.sm}>
        <Surface
          level="solid"
          theme={theme}
          radius={RADII.sm}
          paddingHorizontal={SPACING.sm}
          paddingVertical={SPACING.xs}
        >
          <Stack direction="row" align="center" gap={SPACING.xs}>
            {icon ? <Icon name={icon} size={14} color={palette.primary} /> : null}
            <Text role="monoMd" tone="accent" theme={theme} maxLines={1}>
              {keyLabel}
            </Text>
          </Stack>
        </Surface>
        <Text role="labelMd" tone="primary" theme={theme} maxLines={1}>
          {actionLabel}
        </Text>
      </Stack>
    </GlassCard>
  );
}
