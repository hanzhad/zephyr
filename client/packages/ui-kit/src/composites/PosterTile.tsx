import type { ReactElement } from 'react';
import type { ViewStyle } from '@tvos/protocol';
import {
  getThemePalette,
  RADII,
  SPACING,
  type ThemeMode,
} from '../tokens.js';
import {
  Box,
  FocusFrame,
  GlassCard,
  ImageBox,
  Stack,
  Surface,
  Text,
} from '../atoms/index.js';

export interface PosterTileProps {
  title: string;
  subtitle?: string;
  posterUri?: string;
  badge?: string;
  /** 0..1 resume progress */
  progress?: number;
  focused?: boolean;
  width?: number;
  theme?: ThemeMode;
  style?: ViewStyle;
}

/**
 * Zone A1 2:3 PosterTile matching TvosUIKit.html & anti-slop 10-foot rules:
 * - Resting (unfocused): borderless rounded artwork, ZERO text rendered below.
 * - Focused: luminous focus ring + subtle scale lift + compact frosted-glass caption below.
 */
export function PosterTile({
  title,
  subtitle,
  posterUri,
  badge,
  progress,
  focused = false,
  width = 240,
  theme = 'light',
  style,
}: PosterTileProps): ReactElement {
  const palette = getThemePalette(theme);
  const height = Math.round(width * 1.5);
  const hasProgress = typeof progress === 'number' && progress > 0;
  const clamped = hasProgress ? Math.max(0, Math.min(1, progress)) : 0;
  const percentWidth = `${Math.round(clamped * 100)}%` as `${number}%`;

  return (
    <Stack direction="column" gap={SPACING.sm} width={width} style={style}>
      <FocusFrame focused={focused} radius={RADII.lg} theme={theme} scale={1.03}>
        <ImageBox
          src={posterUri}
          width={width}
          height={height}
          radius={RADII.lg}
          fallbackSeed={title}
          theme={theme}
        >
          {badge && focused ? (
            <Box position="absolute" top={SPACING.sm} left={SPACING.sm}>
              <Surface
                level="scrim"
                theme={theme}
                radius={RADII.full}
                paddingHorizontal={SPACING.sm}
                paddingVertical={SPACING.xs}
              >
                <Text role="labelSm" tone="onPrimary" theme={theme} maxLines={1}>
                  {badge}
                </Text>
              </Surface>
            </Box>
          ) : null}

          {hasProgress ? (
            <Box
              position="absolute"
              left={SPACING.sm}
              right={SPACING.sm}
              bottom={SPACING.sm}
              height={4}
              borderRadius={RADII.full}
              overflow="hidden"
              backgroundColor={palette.glassProgressTrack}
            >
              <Surface
                level="primary"
                theme={theme}
                radius={RADII.full}
                style={{ width: percentWidth, height: 4 }}
              />
            </Box>
          ) : null}
        </ImageBox>
      </FocusFrame>

      {focused ? (
        <GlassCard
          intensity="elevated"
          theme={theme}
          radius={RADII.md}
          padding={SPACING.sm}
          paddingHorizontal={SPACING.md}
        >
          <Stack direction="column" gap={SPACING.xs}>
            <Text role="labelMd" tone="primary" theme={theme} maxLines={1}>
              {title}
            </Text>
            {subtitle ? (
              <Text role="labelSm" tone="secondary" theme={theme} maxLines={1}>
                {subtitle}
              </Text>
            ) : null}
          </Stack>
        </GlassCard>
      ) : null}
    </Stack>
  );
}
