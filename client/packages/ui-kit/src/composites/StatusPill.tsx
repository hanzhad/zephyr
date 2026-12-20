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
  Stack,
  StatusDot,
  Surface,
  Text,
  type SurfaceLevel,
  type TextTone,
} from '../atoms/index.js';

export type StatusPillTone =
  | 'neutral'
  | 'accent'
  | 'live'
  | 'success'
  | 'warning'
  | 'error';

export interface StatusPillProps {
  label: string;
  tone?: StatusPillTone;
  showDot?: boolean;
  icon?: IconName;
  mono?: boolean;
  theme?: ThemeMode;
  style?: ViewStyle;
}

/**
 * Zone A1 compact spatial frosted-glass status pill.
 * Restricts broadcast-red strictly to 'live' and 'error' tones.
 */
export function StatusPill({
  label,
  tone = 'neutral',
  showDot = false,
  icon,
  mono = false,
  theme = 'light',
  style,
}: StatusPillProps): ReactElement {
  const palette = getThemePalette(theme);

  const surfaceLevel: SurfaceLevel =
    tone === 'live'
      ? 'live'
      : tone === 'error'
        ? 'error'
        : tone === 'accent'
          ? 'solid'
          : 'floating';

  const textTone: TextTone =
    tone === 'live'
      ? 'onPrimary'
      : tone === 'error'
        ? 'error'
        : tone === 'accent'
          ? 'accent'
          : tone === 'success'
            ? 'success'
            : tone === 'warning'
              ? 'warning'
              : 'primary';

  const iconColor =
    tone === 'live'
      ? palette.onPrimary
      : tone === 'error'
        ? palette.error
        : tone === 'accent'
          ? palette.primary
          : tone === 'success'
            ? palette.success
            : tone === 'warning'
              ? palette.warning
              : palette.onSurface;

  const dotTone =
    tone === 'live'
      ? 'live'
      : tone === 'error'
        ? 'error'
        : tone === 'success'
          ? 'success'
          : tone === 'warning'
            ? 'warning'
            : tone === 'accent'
              ? 'accent'
              : 'muted';

  return (
    <Surface
      level={surfaceLevel}
      theme={theme}
      radius={RADII.full}
      paddingHorizontal={SPACING.md}
      paddingVertical={SPACING.xs}
      style={style}
    >
      <Stack direction="row" align="center" gap={SPACING.xs}>
        {showDot ? <StatusDot tone={dotTone} size={8} theme={theme} /> : null}
        {icon ? <Icon name={icon} size={14} color={iconColor} /> : null}
        <Text
          role={mono ? 'monoMd' : 'labelSm'}
          tone={textTone}
          theme={theme}
          maxLines={1}
        >
          {label}
        </Text>
      </Stack>
    </Surface>
  );
}
