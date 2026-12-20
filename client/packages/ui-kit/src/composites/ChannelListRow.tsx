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
  Box,
  FocusFrame,
  GlassCard,
  ImageBox,
  Stack,
  Surface,
  Text,
} from '../atoms/index.js';

export interface ChannelListRowProps {
  title: string;
  channelNumber?: number;
  logoUri?: string;
  icon?: IconName;
  programTitle?: string;
  timeRange?: string;
  /** 0..1 progress along current broadcast */
  progress?: number;
  focused?: boolean;
  active?: boolean;
  /** 'live' = progressive-disclosure channel row; 'archive' = in-card Catch-Up Archive row */
  mode?: 'live' | 'archive';
  hasArchive?: boolean;
  theme?: ThemeMode;
  style?: ViewStyle;
}

/**
 * Zone A1 ChannelListRow matching DESIGN.md & TvosUIKit.html progressive disclosure:
 * - Resting (unfocused): calm 1-line row (icon/logo + channel name)
 * - Focused: luminous 90% white glass + focus ring + expanded program title, timecode,
 *   4px thin progress line, and vector chevronRight cue (zero dingbats).
 * - Archive mode: in-card flip Catch-Up Archive program row.
 */
export function ChannelListRow({
  title,
  channelNumber,
  logoUri,
  icon = 'tv',
  programTitle,
  timeRange,
  progress = 0,
  focused = false,
  active = false,
  mode = 'live',
  hasArchive = true,
  theme = 'light',
  style,
}: ChannelListRowProps): ReactElement {
  const palette = getThemePalette(theme);
  const clampedProgress = Math.max(0, Math.min(1, progress));
  const percentWidth = `${Math.round(clampedProgress * 100)}%` as `${number}%`;

  const leadingVisual =
    logoUri && logoUri.trim().length > 0 ? (
      <ImageBox
        src={logoUri}
        width={28}
        height={28}
        radius={RADII.sm}
        resizeMode="contain"
        theme={theme}
      />
    ) : (
      <Icon
        name={mode === 'archive' ? 'history' : icon}
        size={20}
        color={focused || active ? palette.primary : palette.onSurfaceVariant}
      />
    );

  if (!focused && mode === 'live') {
    return (
      <Box
        paddingHorizontal={SPACING.md}
        paddingVertical={SPACING.sm}
        borderRadius={RADII.lg}
        style={style}
      >
        <Stack direction="row" align="center" gap={SPACING.md}>
          {leadingVisual}
          {channelNumber !== undefined ? (
            <Text role="monoMd" tone="secondary" theme={theme} maxLines={1}>
              {String(channelNumber).padStart(2, '0')}
            </Text>
          ) : null}
          <Box flexGrow={1} flexShrink={1}>
            <Text
              role="bodyLg"
              tone={active ? 'accent' : 'primary'}
              theme={theme}
              maxLines={1}
            >
              {title}
            </Text>
          </Box>
        </Stack>
      </Box>
    );
  }

  const subtitleParts: string[] = [];
  if (programTitle) subtitleParts.push(programTitle);
  if (timeRange) subtitleParts.push(timeRange);
  const subtitle = subtitleParts.join(' · ');

  return (
    <FocusFrame
      focused={focused}
      radius={RADII.lg}
      theme={theme}
      scale={1.02}
      style={style}
    >
      <GlassCard
        intensity={focused ? 'focused' : 'tonal'}
        theme={theme}
        radius={RADII.lg}
        padding={SPACING.md}
        specularRim={!focused}
      >
        <Stack direction="column" gap={SPACING.sm}>
          <Stack direction="row" align="center" justify="space-between" gap={SPACING.md}>
            <Stack
              direction="row"
              align="center"
              gap={SPACING.md}
              flexGrow={1}
              flexShrink={1}
            >
              {leadingVisual}
              <Stack direction="column" gap={SPACING.xs} flexGrow={1} flexShrink={1}>
                <Text
                  role={mode === 'archive' ? 'labelLg' : 'titleMd'}
                  tone="primary"
                  theme={theme}
                  maxLines={1}
                >
                  {channelNumber !== undefined && mode === 'live'
                    ? `${String(channelNumber).padStart(2, '0')} · ${title}`
                    : title}
                </Text>
                {subtitle.length > 0 ? (
                  <Text
                    role={mode === 'archive' ? 'monoMd' : 'bodyMd'}
                    tone="secondary"
                    theme={theme}
                    maxLines={1}
                  >
                    {subtitle}
                  </Text>
                ) : null}
              </Stack>
            </Stack>

            {hasArchive || mode === 'archive' ? (
              <Icon
                name={mode === 'archive' ? 'play' : 'chevronRight'}
                size={20}
                color={focused ? palette.primary : palette.onSurfaceVariant}
              />
            ) : null}
          </Stack>

          {mode === 'live' ? (
            <Box
              width="100%"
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
        </Stack>
      </GlassCard>
    </FocusFrame>
  );
}
