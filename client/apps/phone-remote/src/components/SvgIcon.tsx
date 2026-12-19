import React, { useMemo } from 'react';
import {
  getBrandMarkDataUri,
  getBrandMarkSvgString,
  getIconSvgString,
  getQrSvgString,
  type BrandMarkName,
  type IconName,
} from '@tvos/ui-kit';

export interface SvgIconProps {
  name: IconName;
  size?: number;
  color?: string;
  className?: string;
}

export const SvgIcon: React.FC<SvgIconProps> = ({
  name,
  size = 18,
  color = 'currentColor',
  className,
}) => {
  const html = useMemo(
    () => getIconSvgString(name, color, size),
    [name, color, size]
  );
  return (
    <span
      className={className ? `pr-svg-icon ${className}` : 'pr-svg-icon'}
      aria-hidden="true"
      dangerouslySetInnerHTML={{ __html: html }}
    />
  );
};

export interface BrandMarkSvgProps {
  name: BrandMarkName;
  size?: number;
  className?: string;
}

export const BrandMarkSvg: React.FC<BrandMarkSvgProps> = ({
  name,
  size = 24,
  className,
}) => {
  const html = useMemo(() => getBrandMarkSvgString(name, size), [name, size]);
  return (
    <span
      className={className ? `pr-brand-mark ${className}` : 'pr-brand-mark'}
      aria-hidden="true"
      dangerouslySetInnerHTML={{ __html: html }}
    />
  );
};

export interface QrCodeSvgProps {
  value: string;
  size?: number;
  className?: string;
}

export const QrCodeSvg: React.FC<QrCodeSvgProps> = ({
  value,
  size = 148,
  className,
}) => {
  const html = useMemo(
    () => getQrSvgString(value, size, '#0B0D11', '#FFFFFF'),
    [value, size]
  );
  return (
    <span
      className={className ? `pr-qr-code ${className}` : 'pr-qr-code'}
      role="img"
      aria-label="QR"
      data-testid="qr-code-svg"
      dangerouslySetInnerHTML={{ __html: html }}
    />
  );
};

export function isFallbackArtUri(uri: string | undefined | null): boolean {
  if (!uri) return true;
  const trimmed = uri.trim();
  return trimmed.length === 0 || trimmed.startsWith('cache://thumb/idle');
}

export function getVectorFallbackArtUri(
  kind: BrandMarkName = 'live-tv',
  size = 64
): string {
  return getBrandMarkDataUri(kind, size);
}
