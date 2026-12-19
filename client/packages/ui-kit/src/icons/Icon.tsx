import type { ReactElement } from 'react';
import { Image } from '@tvos/reconciler';
import type { ViewStyle } from '@tvos/protocol';
import { COLORS } from '../tokens.js';
import { getIconDataUri, type IconName } from './icons.js';

export interface IconProps {
  name: IconName;
  size?: number;
  color?: number | string;
  style?: ViewStyle;
}

/**
 * Crisp vector SVG icon rendered via CanvasBackend <Image> data URI.
 * Zero Unicode symbol hacks, zero tofu glyphs.
 */
export function Icon({
  name,
  size = 24,
  color = COLORS.textPrimary,
  style,
}: IconProps): ReactElement {
  const uri = getIconDataUri(name, color, size);
  return (
    <Image
      src={uri}
      resizeMode="contain"
      style={{
        width: size,
        height: size,
        ...style,
      }}
    />
  );
}
