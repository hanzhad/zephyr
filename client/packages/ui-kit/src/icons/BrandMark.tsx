import type { ReactElement } from 'react';
import { Image } from '@tvos/reconciler';
import type { ViewStyle } from '@tvos/protocol';
import { getBrandMarkDataUri, type BrandMarkName } from './brand-marks.js';

export interface BrandMarkProps {
  name: BrandMarkName;
  size?: number;
  style?: ViewStyle;
}

/**
 * Crisp multi-color vector brand emblem rendered via CanvasBackend <Image>.
 * Zero letter-box placeholders.
 */
export function BrandMark({ name, size = 96, style }: BrandMarkProps): ReactElement {
  const uri = getBrandMarkDataUri(name, size);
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
