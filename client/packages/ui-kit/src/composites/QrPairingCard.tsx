import type { ReactElement } from 'react';
import type { ViewStyle } from '@tvos/protocol';
import { RADII, SPACING, type ThemeMode } from '../tokens.js';
import { QrMatrix } from '../icons/index.js';
import { GlassCard, Stack, Surface, Text } from '../atoms/index.js';

export interface QrPairingCardProps {
  title: string;
  subtitle: string;
  qrValue: string;
  pairingCode?: string;
  urlLabel?: string;
  qrSize?: number;
  theme?: ThemeMode;
  style?: ViewStyle;
}

/**
 * Zone A1 Spatial Frosted-Glass QR Pairing Card matching TvosUIKit.html.
 * Renders a real scannable ISO/IEC 18004 vector QR matrix with optional monospace pairing code pill.
 */
export function QrPairingCard({
  title,
  subtitle,
  qrValue,
  pairingCode,
  urlLabel,
  qrSize = 112,
  theme = 'light',
  style,
}: QrPairingCardProps): ReactElement {
  return (
    <GlassCard
      intensity="base"
      theme={theme}
      radius={RADII.xl}
      padding={SPACING.md}
      style={style}
    >
      <Stack direction="row" align="center" gap={SPACING.md}>
        <QrMatrix value={qrValue} size={qrSize} />

        <Stack direction="column" gap={SPACING.xs} flexGrow={1} flexShrink={1}>
          <Text role="titleMd" tone="primary" theme={theme} maxLines={1}>
            {title}
          </Text>
          <Text role="bodyMd" tone="secondary" theme={theme} maxLines={2}>
            {subtitle}
          </Text>

          {pairingCode ? (
            <Surface
              level="solid"
              theme={theme}
              radius={RADII.full}
              paddingHorizontal={SPACING.md}
              paddingVertical={SPACING.xs}
            >
              <Text role="monoMd" tone="accent" theme={theme} maxLines={1}>
                {pairingCode}
              </Text>
            </Surface>
          ) : null}

          {urlLabel ? (
            <Text role="monoMd" tone="secondary" theme={theme} maxLines={1}>
              {urlLabel}
            </Text>
          ) : null}
        </Stack>
      </Stack>
    </GlassCard>
  );
}
