import type { ReactElement, ReactNode } from 'react';
import type { ViewStyle } from '@tvos/protocol';
import {
  getThemePalette,
  RADII,
  SPACING,
  type ThemeMode,
} from '../tokens.js';
import { Icon } from '../icons/index.js';
import { BaseButton, GlassCard, Stack, Text } from '../atoms/index.js';

export interface GlassDrillCardProps {
  width?: number;
  header?: ReactNode;
  /** When flipped into Catch-Up Archive view inside the same card */
  flippedTitle?: string;
  flippedSubtitle?: string;
  backLabel?: string;
  backFocused?: boolean;
  theme?: ThemeMode;
  style?: ViewStyle;
  children?: ReactNode;
}

/**
 * Zone A1 floating 390px Spatial Frosted-Glass drill-down blade matching TvosUIKit.html.
 * Supports in-card flip header for Catch-Up Archive without adding extra sidebars or splitters.
 */
export function GlassDrillCard({
  width = 390,
  header,
  flippedTitle,
  flippedSubtitle,
  backLabel,
  backFocused = false,
  theme = 'light',
  style,
  children,
}: GlassDrillCardProps): ReactElement {
  const palette = getThemePalette(theme);
  const isFlipped = typeof flippedTitle === 'string' && flippedTitle.length > 0;

  return (
    <GlassCard
      intensity="base"
      theme={theme}
      radius={RADII.xl}
      padding={SPACING.md}
      style={{
        width,
        ...style,
      }}
    >
      <Stack direction="column" gap={SPACING.md}>
        {isFlipped ? (
          <Stack direction="row" align="center" gap={SPACING.sm}>
            <BaseButton
              variant="icon"
              focused={backFocused}
              theme={theme}
              height={36}
              width={36}
              leading={
                <Icon
                  name="chevronLeft"
                  size={18}
                  color={backFocused ? palette.primary : palette.onSurface}
                />
              }
            />
            <Stack direction="column" gap={SPACING.xs} flexGrow={1} flexShrink={1}>
              <Text role="titleMd" tone="primary" theme={theme} maxLines={1}>
                {flippedTitle}
              </Text>
              {flippedSubtitle || backLabel ? (
                <Text role="labelSm" tone="secondary" theme={theme} maxLines={1}>
                  {flippedSubtitle ?? backLabel}
                </Text>
              ) : null}
            </Stack>
          </Stack>
        ) : null}

        {header}

        <Stack direction="column" gap={SPACING.xs}>
          {children}
        </Stack>
      </Stack>
    </GlassCard>
  );
}
