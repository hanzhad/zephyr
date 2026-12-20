import type { ReactElement } from 'react';
import type { ViewStyle } from '@tvos/protocol';
import {
  getThemePalette,
  RADII,
  SPACING,
  type ThemeMode,
} from '../tokens.js';
import { Icon, type IconName } from '../icons/index.js';
import {
  BaseButton,
  FocusFrame,
  GlassCard,
  Stack,
  StatusDot,
  Text,
  type ButtonVariant,
  type StatusDotTone,
} from '../atoms/index.js';

export interface StatusRowCardProps {
  title: string;
  subtitle?: string;
  statusLabel?: string;
  statusTone?: StatusDotTone;
  icon?: IconName;
  actionLabel?: string;
  actionVariant?: Exclude<ButtonVariant, 'primary'>;
  focused?: boolean;
  theme?: ThemeMode;
  style?: ViewStyle;
}

/**
 * Zone A1 status row card with optional non-competing tonal/secondary/destructive action button.
 * Prevents multiple competing Primary CTAs in account/system lists.
 */
export function StatusRowCard({
  title,
  subtitle,
  statusLabel,
  statusTone = 'muted',
  icon,
  actionLabel,
  actionVariant = 'tonal',
  focused = false,
  theme = 'light',
  style,
}: StatusRowCardProps): ReactElement {
  const palette = getThemePalette(theme);

  return (
    <FocusFrame focused={focused} radius={RADII.lg} theme={theme} scale={1.02} style={style}>
      <GlassCard
        intensity={focused ? 'focused' : 'tonal'}
        theme={theme}
        radius={RADII.lg}
        padding={SPACING.md}
        specularRim={!focused}
      >
        <Stack direction="row" align="center" justify="space-between" gap={SPACING.md}>
          <Stack
            direction="row"
            align="center"
            gap={SPACING.md}
            flexGrow={1}
            flexShrink={1}
          >
            {icon ? (
              <Icon
                name={icon}
                size={22}
                color={focused ? palette.primary : palette.onSurfaceVariant}
              />
            ) : null}
            <Stack direction="column" gap={SPACING.xs} flexGrow={1} flexShrink={1}>
              <Text role="titleMd" tone="primary" theme={theme} maxLines={1}>
                {title}
              </Text>
              {subtitle ? (
                <Text role="bodyMd" tone="secondary" theme={theme} maxLines={1}>
                  {subtitle}
                </Text>
              ) : null}
              {statusLabel ? (
                <Stack direction="row" align="center" gap={SPACING.xs}>
                  <StatusDot tone={statusTone} size={8} theme={theme} />
                  <Text role="labelSm" tone="secondary" theme={theme} maxLines={1}>
                    {statusLabel}
                  </Text>
                </Stack>
              ) : null}
            </Stack>
          </Stack>

          {actionLabel ? (
            <BaseButton
              label={actionLabel}
              variant={actionVariant}
              focused={focused}
              theme={theme}
              height={40}
              paddingHorizontal={SPACING.md}
            />
          ) : null}
        </Stack>
      </GlassCard>
    </FocusFrame>
  );
}
