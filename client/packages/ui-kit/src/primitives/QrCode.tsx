import type { ReactElement } from 'react';
import { Image, Text, View } from '@tvos/reconciler';
import type { ViewStyle } from '@tvos/protocol';
import { getQrSvgDataUri } from '../icons/index.js';
import { COLORS, RADII, TYPOGRAPHY } from '../tokens.js';

export interface QrCodeProps {
  /** URL or text payload to encode into a real scannable QR matrix */
  value: string;
  /** Width & height in pixels (default 168 per CJ-2) */
  size?: number;
  /** Optional short caption below the QR code */
  caption?: string;
  borderRadius?: number;
  style?: ViewStyle;
}

/**
 * Deterministic real scannable QR Code rendered as a crisp SVG data URI
 * with mandatory quiet zone. NEVER renders a grey "QR" placeholder box.
 */
export function QrCode({
  value,
  size = 168,
  caption,
  borderRadius = RADII.lg,
  style,
}: QrCodeProps): ReactElement {
  const safeSize = Math.max(64, Math.round(size));
  const uri = getQrSvgDataUri(value, safeSize, '#0B0D11', '#FFFFFF');

  return (
    <View style={{ alignItems: 'center', gap: 8, ...style }}>
      <View
        style={{
          width: safeSize,
          height: safeSize,
          borderRadius,
          backgroundColor: COLORS.white,
          overflow: 'hidden',
        }}
      >
        <Image
          src={uri}
          resizeMode="contain"
          style={{
            width: safeSize,
            height: safeSize,
            borderRadius,
          }}
        />
      </View>
      {caption ? (
        <Text
          maxLines={1}
          style={{
            ...TYPOGRAPHY.meta,
            fontSize: 16,
            color: COLORS.textMuted,
            textAlign: 'center',
          }}
        >
          {caption}
        </Text>
      ) : null}
    </View>
  );
}
