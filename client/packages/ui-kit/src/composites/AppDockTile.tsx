import type { ReactElement } from 'react';
import type { ViewStyle } from '@tvos/protocol';
import {
  getThemePalette,
  RADII,
  SPACING,
  type ThemeMode,
} from '../tokens.js';
import {
  BrandMark,
  Icon,
  type BrandMarkName,
  type IconName,
} from '../icons/index.js';
import {
  Box,
  FocusFrame,
  GlassCard,
  Stack,
  Text,
} from '../atoms/index.js';

export interface AppDockTileProps {
  label: string;
  subtitle?: string;
  brandMark?: BrandMarkName;
  icon?: IconName;
  focused?: boolean;
  showLabelOnlyOnFocus?: boolean;
  width?: number;
  height?: number;
  theme?: ThemeMode;
  style?: ViewStyle;
}

/**
 * Zone A1 spatial frosted-glass Home Launcher App Dock tile.
 * Renders a crisp vector BrandMark or Icon; hides caption when unfocused by default.
 */
export function AppDockTile({
  label,
  subtitle,
  brandMark,
  icon = 'tv',
  focused = false,
  showLabelOnlyOnFocus = true,
  width = 240,
  height = 176,
  theme = 'light',
  style,
}: AppDockTileProps): ReactElement {
  const palette = getThemePalette(theme);
  const showCaption = !showLabelOnlyOnFocus || focused;

  return (
    <Stack direction="column" align="center" gap={SPACING.sm} style={style}>
      <FocusFrame
        focused={focused}
        radius={RADII.xl}
        theme={theme}
        scale={1.05}
      >
        <GlassCard
          intensity={focused ? 'focused' : 'base'}
          theme={theme}
          radius={RADII.xl}
          padding={SPACING.lg}
          specularRim={!focused}
          style={{
            width,
            height,
            alignItems: 'center',
            justifyContent: 'center',
          }}
        >
          {brandMark ? (
            <BrandMark name={brandMark} size={84} />
          ) : (
            <Icon
              name={icon}
              size={56}
              color={focused ? palette.primary : palette.onSurface}
            />
          )}
        </GlassCard>
      </FocusFrame>

      {showCaption ? (
        <GlassCard
          intensity="elevated"
          theme={theme}
          radius={RADII.full}
          padding={0}
          paddingHorizontal={SPACING.md}
          paddingVertical={SPACING.xs}
        >
          <Stack direction="column" align="center" gap={0}>
            <Text role="labelLg" tone="primary" theme={theme} maxLines={1}>
              {label}
            </Text>
            {subtitle ? (
              <Text role="labelSm" tone="secondary" theme={theme} maxLines={1}>
                {subtitle}
              </Text>
            ) : null}
          </Stack>
        </GlassCard>
      ) : (
        <Box height={32} />
      )}
    </Stack>
  );
}
