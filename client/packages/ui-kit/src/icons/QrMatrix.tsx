import type { ReactElement } from 'react';
import { Image, View } from '@tvos/reconciler';
import type { ViewStyle } from '@tvos/protocol';
import { COLORS, RADII, SPACING } from '../tokens.js';
import { getQrSvgDataUri } from './qr-svg.js';

export interface QrMatrixProps {
  value: string;
  size?: number;
  fgColor?: string;
  bgColor?: string;
  padding?: number;
  style?: ViewStyle;
}

/**
 * Zone A0 vector QR matrix primitive backed by ISO/IEC 18004 SVG encoding.
 * Renders a scannable high-contrast quiet-zone QR code via reconciler <Image>.
 */
export function QrMatrix({
  value,
  size = 136,
  fgColor = '#181C23',
  bgColor = '#FFFFFF',
  padding = SPACING.sm,
  style,
}: QrMatrixProps): ReactElement {
  const safeValue = value.trim().length > 0 ? value : 'https://zephyr.local';
  const uri = getQrSvgDataUri(safeValue, size, fgColor, bgColor);

  return (
    <View
      style={{
        width: size + padding * 2,
        height: size + padding * 2,
        borderRadius: RADII.md,
        backgroundColor: COLORS.white,
        padding,
        alignItems: 'center',
        justifyContent: 'center',
        ...style,
      }}
    >
      <Image
        src={uri}
        resizeMode="contain"
        style={{
          width: size,
          height: size,
        }}
      />
    </View>
  );
}
