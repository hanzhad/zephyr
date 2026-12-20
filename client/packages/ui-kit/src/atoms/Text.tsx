import type { ReactElement, ReactNode } from 'react';
import { Text as ReconcilerText } from '@tvos/reconciler';
import type { TextStyle } from '@tvos/protocol';
import {
  getThemePalette,
  TYPOGRAPHY,
  type ThemeMode,
  type TypographyRole,
} from '../tokens.js';

export type TextTone =
  | 'primary'
  | 'secondary'
  | 'accent'
  | 'onPrimary'
  | 'onAccent'
  | 'inverse'
  | 'error'
  | 'live'
  | 'success'
  | 'warning';

export interface TextProps {
  role?: TypographyRole;
  tone?: TextTone;
  theme?: ThemeMode;
  align?: TextStyle['textAlign'];
  maxLines?: number;
  style?: TextStyle;
  children?: ReactNode;
}

/**
 * Zone A0 typography-role atom wrapping @tvos/reconciler <Text>.
 */
export function Text({
  role = 'bodyLg',
  tone = 'primary',
  theme = 'light',
  align,
  maxLines,
  style,
  children,
}: TextProps): ReactElement {
  const palette = getThemePalette(theme);
  const base = TYPOGRAPHY[role];

  const color =
    tone === 'secondary'
      ? palette.onSurfaceVariant
      : tone === 'accent'
        ? palette.primary
        : tone === 'onPrimary' || tone === 'onAccent'
          ? palette.onPrimary
          : tone === 'inverse'
            ? palette.inverseOnSurface
            : tone === 'error'
              ? palette.error
              : tone === 'live'
                ? palette.liveBadge
                : tone === 'success'
                  ? palette.success
                  : tone === 'warning'
                    ? palette.warning
                    : palette.onSurface;

  return (
    <ReconcilerText
      maxLines={maxLines}
      style={{
        ...base,
        color,
        ...(align !== undefined ? { textAlign: align } : undefined),
        ...style,
      }}
    >
      {children}
    </ReconcilerText>
  );
}
