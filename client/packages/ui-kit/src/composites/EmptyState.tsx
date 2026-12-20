import type { ReactElement } from 'react';
import type { ViewStyle } from '@tvos/protocol';
import {
  getThemePalette,
  RADII,
  SPACING,
  type ThemeMode,
} from '../tokens.js';
import { Icon, type IconName } from '../icons/index.js';
import { BaseButton, GlassCard, Stack, Text } from '../atoms/index.js';

export interface EmptyStateProps {
  title: string;
  subtitle?: string;
  icon?: IconName;
  actionLabel?: string;
  actionFocused?: boolean;
  theme?: ThemeMode;
  style?: ViewStyle;
}

/**
 * Zone A1 calm Spatial Frosted-Glass EmptyState.
 * Must only be rendered when !loading && !settling && count === 0.
 */
export function EmptyState({
  title,
  subtitle,
  icon = 'info',
  actionLabel,
  actionFocused = false,
  theme = 'light',
  style,
}: EmptyStateProps): ReactElement {
  const palette = getThemePalette(theme);

  return (
    <GlassCard
      intensity="base"
      theme={theme}
      radius={RADII.xl}
      padding={SPACING.xl}
      style={{
        width: 520,
        alignItems: 'center',
        ...style,
      }}
    >
      <Stack direction="column" align="center" gap={SPACING.md}>
        <Icon name={icon} size={40} color={palette.primary} />
        <Text role="headlineMd" tone="primary" theme={theme} align="center" maxLines={2}>
          {title}
        </Text>
        {subtitle ? (
          <Text role="bodyMd" tone="secondary" theme={theme} align="center" maxLines={3}>
            {subtitle}
          </Text>
        ) : null}
        {actionLabel ? (
          <BaseButton
            label={actionLabel}
            variant="primary"
            focused={actionFocused}
            theme={theme}
          />
        ) : null}
      </Stack>
    </GlassCard>
  );
}
