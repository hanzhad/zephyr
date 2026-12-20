import type { ReactElement } from 'react';
import type { ViewStyle } from '@tvos/protocol';
import {
  getThemePalette,
  RADII,
  SPACING,
  type ThemeMode,
} from '../tokens.js';
import { Icon } from '../icons/index.js';
import {
  BaseButton,
  Box,
  GlassCard,
  Stack,
  Surface,
  Text,
} from '../atoms/index.js';
import { StatusPill } from './StatusPill.js';

export interface TimelineTick {
  id: string;
  /** 0..1 normalized position along the bar */
  position: number;
}

export interface TimelineScrubberProps {
  /** 0..1 normalized playback progress */
  progress: number;
  elapsedLabel: string;
  durationLabel: string;
  paused?: boolean;
  playPauseFocused?: boolean;
  scrubberFocused?: boolean;
  isLive?: boolean;
  liveLabel?: string;
  ticks?: readonly TimelineTick[];
  width?: ViewStyle['width'];
  theme?: ThemeMode;
  style?: ViewStyle;
}

/**
 * Zone A1 floating Spatial Frosted-Glass pill TimelineScrubber matching TvosUIKit.html.
 */
export function TimelineScrubber({
  progress,
  elapsedLabel,
  durationLabel,
  paused = false,
  playPauseFocused = false,
  scrubberFocused = false,
  isLive = false,
  liveLabel = 'LIVE',
  ticks,
  width = 960,
  theme = 'light',
  style,
}: TimelineScrubberProps): ReactElement {
  const palette = getThemePalette(theme);
  const clamped = Math.max(0, Math.min(1, progress));
  const fillPercent = `${Math.round(clamped * 100)}%` as `${number}%`;

  return (
    <GlassCard
      intensity="base"
      theme={theme}
      radius={RADII.full}
      padding={0}
      paddingHorizontal={SPACING.lg}
      paddingVertical={SPACING.md}
      style={{
        width,
        ...style,
      }}
    >
      <Stack direction="row" align="center" gap={SPACING.md}>
        <BaseButton
          variant="primary"
          focused={playPauseFocused}
          theme={theme}
          height={42}
          width={42}
          paddingHorizontal={0}
          leading={
            <Icon
              name={paused ? 'play' : 'pause'}
              size={20}
              color={playPauseFocused ? palette.onPrimary : palette.onSurface}
            />
          }
        />

        <Text role="monoMd" tone="primary" theme={theme} maxLines={1}>
          {elapsedLabel}
        </Text>

        <Box
          flexGrow={1}
          flexShrink={1}
          height={scrubberFocused ? 12 : 8}
          borderRadius={RADII.full}
          backgroundColor={palette.glassProgressTrack}
          overflow="hidden"
          style={
            scrubberFocused
              ? {
                  borderWidth: 2,
                  borderColor: palette.focusRing,
                }
              : undefined
          }
        >
          <Surface
            level={isLive ? 'live' : 'primary'}
            theme={theme}
            radius={RADII.full}
            style={{
              width: fillPercent,
              height: '100%',
            }}
          />
          {ticks?.map((tick) => {
            const leftPct = Math.max(0, Math.min(100, Math.round(tick.position * 100)));
            return (
              <Box
                key={tick.id}
                position="absolute"
                top={0}
                bottom={0}
                left={leftPct}
                width={2}
                backgroundColor={palette.glassSolid}
              />
            );
          })}
        </Box>

        {isLive ? (
          <StatusPill label={liveLabel} tone="live" showDot theme={theme} />
        ) : (
          <Text role="monoMd" tone="secondary" theme={theme} maxLines={1}>
            {durationLabel}
          </Text>
        )}
      </Stack>
    </GlassCard>
  );
}
