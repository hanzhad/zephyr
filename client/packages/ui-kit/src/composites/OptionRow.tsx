import type { ReactElement } from 'react';
import type { ViewStyle } from '@tvos/protocol';
import {
  getThemePalette,
  RADII,
  SPACING,
  type ThemeMode,
} from '../tokens.js';
import { Icon, type IconName } from '../icons/index.js';
import { FocusFrame, GlassCard, Stack, Text } from '../atoms/index.js';

export interface OptionRowProps {
  label: string;
  subtitle?: string;
  value?: string;
  icon?: IconName;
  selected?: boolean;
  focused?: boolean;
  showChevron?: boolean;
  theme?: ThemeMode;
  style?: ViewStyle;
}

/**
 * Zone A1 selectable option / disclosure row (Icon · Label · Value >).
 * Replaces ad-hoc local option rows across Settings, Language, and Modals.
 */
export function OptionRow({
  label,
  subtitle,
  value,
  icon,
  selected = false,
  focused = false,
  showChevron = false,
  theme = 'light',
  style,
}: OptionRowProps): ReactElement {
  const palette = getThemePalette(theme);

  return (
    <FocusFrame focused={focused} radius={RADII.lg} theme={theme} scale={1.02} style={style}>
      <GlassCard
        intensity={focused ? 'focused' : selected ? 'elevated' : 'tonal'}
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
                size={20}
                color={
                  focused || selected ? palette.primary : palette.onSurfaceVariant
                }
              />
            ) : null}
            <Stack direction="column" gap={SPACING.xs} flexGrow={1} flexShrink={1}>
              <Text role="labelLg" tone="primary" theme={theme} maxLines={1}>
                {label}
              </Text>
              {subtitle ? (
                <Text role="bodyMd" tone="secondary" theme={theme} maxLines={1}>
                  {subtitle}
                </Text>
              ) : null}
            </Stack>
          </Stack>

          <Stack direction="row" align="center" gap={SPACING.sm}>
            {value ? (
              <Text
                role="labelMd"
                tone={selected ? 'accent' : 'secondary'}
                theme={theme}
                maxLines={1}
              >
                {value}
              </Text>
            ) : null}
            {selected ? (
              <Icon name="check" size={18} color={palette.primary} />
            ) : showChevron ? (
              <Icon
                name="chevronRight"
                size={18}
                color={focused ? palette.primary : palette.onSurfaceVariant}
              />
            ) : null}
          </Stack>
        </Stack>
      </GlassCard>
    </FocusFrame>
  );
}
