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
import { StatusPill } from './StatusPill.js';

export interface VideoTileProps {
  title: string;
  subtitle?: string;
  thumbnailUri?: string;
  durationLabel?: string;
  isLive?: boolean;
  liveLabel?: string;
  /** 0..1 watch progress */
  progress?: number;
  focused?: boolean;
  width?: number;
  theme?: ThemeMode;
  style?: ViewStyle;
}

/**
 * Zone A1 16:9 VideoTile matching TvosUIKit.html:
 * - Resting (unfocused): borderless rounded 16:9 artwork, ZERO text below.
 * - Focused: luminous focus ring + optional duration/LIVE corner pill + compact frosted-glass caption below.
 */
export function VideoTile({
  title,
  subtitle,
  thumbnailUri,
  durationLabel,
  isLive = false,
  liveLabel = 'LIVE',
  progress,
  focused = false,
  width = 360,
  theme = 'light',
  style,
}: VideoTileProps): ReactElement {
  const palette = getThemePalette(theme);
  const height = Math.round((width * 9) / 16);
  const hasProgress = typeof progress === 'number' && progress > 0;
  const clamped = hasProgress ? Math.max(0, Math.min(1, progress)) : 0;
  const percentWidth = `${Math.round(clamped * 100)}%` as `${number}%`;

  return (
    <Stack direction="column" gap={SPACING.sm} width={width} style={style}>
      <FocusFrame focused={focused} radius={RADII.lg} theme={theme} scale={1.02}>
        <ImageBox
          src={thumbnailUri}
          width={width}
          height={height}
          radius={RADII.lg}
          fallbackSeed={title}
          theme={theme}
        >
          {focused && isLive ? (
            <Box position="absolute" bottom={SPACING.sm} right={SPACING.sm}>
              <StatusPill label={liveLabel} tone="live" showDot theme={theme} />
            </Box>
          ) : focused && durationLabel ? (
            <Box position="absolute" bottom={SPACING.sm} right={SPACING.sm}>
              <Surface
                level="scrim"
                theme={theme}
                radius={RADII.full}
                paddingHorizontal={SPACING.sm}
                paddingVertical={SPACING.xs}
              >
                <Text role="monoMd" tone="onPrimary" theme={theme} maxLines={1}>
                  {durationLabel}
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
