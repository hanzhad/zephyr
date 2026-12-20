import type { ReactElement, ReactNode } from 'react';
import { Image, View } from '@tvos/reconciler';
import type { ViewStyle } from '@tvos/protocol';
import { getThemePalette, pickFallbackPlateColor, RADII, type ThemeMode } from '../tokens.js';

export interface ImageBoxProps {
  src?: string;
  width?: ViewStyle['width'];
  height?: ViewStyle['height'];
  radius?: number;
  resizeMode?: 'cover' | 'contain' | 'stretch';
  fallbackSeed?: string;
  theme?: ThemeMode;
  style?: ViewStyle;
  children?: ReactNode;
}

/**
 * Zone A0 rounded image atom wrapping @tvos/reconciler <Image>.
 * Renders a deterministic fallback tonal plate when src is absent.
 */
export function ImageBox({
  src,
  width,
  height,
  radius = RADII.lg,
  resizeMode = 'cover',
  fallbackSeed,
  theme = 'light',
  style,
  children,
}: ImageBoxProps): ReactElement {
  const palette = getThemePalette(theme);
  const hasSrc = typeof src === 'string' && src.trim().length > 0;
  const fallbackBg = fallbackSeed
    ? pickFallbackPlateColor(fallbackSeed)
    : palette.surfaceContainerHigh;

  return (
    <View
      style={{
        width,
        height,
        borderRadius: radius,
        overflow: 'hidden',
        backgroundColor: hasSrc ? palette.surfaceContainerLow : fallbackBg,
        ...style,
      }}
    >
      {hasSrc ? (
        <Image
          src={src}
          resizeMode={resizeMode}
          style={{
            width: '100%',
            height: '100%',
            borderRadius: radius,
          }}
        />
      ) : null}
      {children}
    </View>
  );
}
