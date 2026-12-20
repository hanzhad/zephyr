import { describe, expect, it } from 'vitest';
import {
  AMBIENT_BACKDROP_DARK_URI,
  AMBIENT_BACKDROP_LIGHT_URI,
  BRAND_MARK_NAMES,
  COLORS,
  CSS_COLORS,
  DARK_PALETTE,
  FONT_FAMILIES,
  ICON_NAMES,
  LANGUAGE_CATALOG,
  LIGHT_PALETTE,
  MOTION,
  RADII,
  SAFE_CONTENT_HEIGHT,
  SAFE_CONTENT_WIDTH,
  SAFE_MARGIN,
  SPACING,
  TV_HEIGHT,
  TV_WIDTH,
  TYPOGRAPHY,
  buildLinearGradientSvgUri,
  encodeQrMatrix,
  getBrandMarkDataUri,
  getIconDataUri,
  getQrSvgDataUri,
  getThemePalette,
  hexColorToRgbaNumber,
  resolveLanguageOption,
  rgbaNumberToCss,
} from '@tvos/ui-kit';

describe('@tvos/ui-kit Spatial Frosted-Glass tokens & vector assets', () => {
  it('encodes exact DESIGN.md 1920x1080 layout, radii, spacing, and motion tokens', () => {
    expect(TV_WIDTH).toBe(1920);
    expect(TV_HEIGHT).toBe(1080);
    expect(SAFE_MARGIN).toBe(48);
    expect(SAFE_CONTENT_WIDTH).toBe(1824);
    expect(SAFE_CONTENT_HEIGHT).toBe(984);

    expect(RADII.sm).toBe(8);
    expect(RADII.default).toBe(12);
    expect(RADII.md).toBe(16);
    expect(RADII.lg).toBe(20);
    expect(RADII.xl).toBe(28);
    expect(RADII.full).toBe(9999);

    expect(SPACING.xs).toBe(4);
    expect(SPACING.sm).toBe(8);
    expect(SPACING.md).toBe(16);
    expect(SPACING.lg).toBe(24);
    expect(SPACING.xl).toBe(32);

    expect(MOTION.focusShiftMs).toBe(120);
    expect(MOTION.drawerExpandMs).toBe(240);
  });

  it('encodes exact DESIGN.md light and dark spatial frosted-glass color tokens', () => {
    expect(rgbaNumberToCss(LIGHT_PALETTE.primary)).toBe('#005ab3');
    expect(rgbaNumberToCss(LIGHT_PALETTE.background)).toBe('#f9f9ff');
    expect(rgbaNumberToCss(LIGHT_PALETTE.onSurface)).toBe('#181c23');
    expect(rgbaNumberToCss(LIGHT_PALETTE.liveBadge)).toBe('#de3730');
    expect(rgbaNumberToCss(LIGHT_PALETTE.error)).toBe('#ba1a1a');

    expect(rgbaNumberToCss(DARK_PALETTE.primary)).toBe('#aac7ff');
    expect(rgbaNumberToCss(DARK_PALETTE.background)).toBe('#10131b');
    expect(rgbaNumberToCss(DARK_PALETTE.onSurface)).toBe('#e0e2ed');

    expect(getThemePalette('light')).toBe(LIGHT_PALETTE);
    expect(getThemePalette('dark')).toBe(DARK_PALETTE);
    expect(CSS_COLORS.primary).toBe('#005ab3');
    expect(hexColorToRgbaNumber('#005AB3')).toBe(0x005ab3ff);
    expect(hexColorToRgbaNumber('#invalid', COLORS.primary)).toBe(COLORS.primary);
  });

  it('declares DESIGN.md typography families, weights, and reconciler-safe roles', () => {
    expect(FONT_FAMILIES.headline).toBe('Instrument Sans');
    expect(FONT_FAMILIES.body).toBe('Plus Jakarta Sans');
    expect(FONT_FAMILIES.mono).toBe('Red Hat Mono');
    expect(FONT_FAMILIES.weights.regular).toBe(400);
    expect(FONT_FAMILIES.weights.medium).toBe(500);
    expect(FONT_FAMILIES.weights.monoRegular).toBe(400);

    expect(TYPOGRAPHY.displayMd.fontSize).toBe(36);
    expect(TYPOGRAPHY.headlineLg.fontSize).toBe(28);
    expect(TYPOGRAPHY.titleMd.fontSize).toBe(18);
    expect(TYPOGRAPHY.bodyLg.fontSize).toBe(16);
    expect(TYPOGRAPHY.monoMd.fontSize).toBe(14);
  });

  it('produces valid SVG data URIs for backdrops, icons, brand marks, and ISO/IEC 18004 QR codes', () => {
    expect(AMBIENT_BACKDROP_LIGHT_URI.startsWith('data:image/svg+xml')).toBe(true);
    expect(AMBIENT_BACKDROP_DARK_URI.startsWith('data:image/svg+xml')).toBe(true);
    const customGrad = buildLinearGradientSvgUri('left-to-right', [
      { offset: '0%', color: '#005AB3', opacity: 0.9 },
      { offset: '100%', color: '#F9F9FF', opacity: 0.1 },
    ]);
    expect(customGrad.startsWith('data:image/svg+xml')).toBe(true);

    expect(ICON_NAMES.length).toBeGreaterThan(35);
    expect(getIconDataUri('chevronRight', COLORS.primary, 20)).toContain('data:image/svg+xml');
    expect(BRAND_MARK_NAMES.length).toBeGreaterThanOrEqual(6);
    expect(getBrandMarkDataUri('live-tv', 84)).toContain('data:image/svg+xml');

    const matrix = encodeQrMatrix('http://192.168.1.24:8080/remote?code=ZPH-492');
    expect(matrix.length).toBeGreaterThanOrEqual(21);
    expect(getQrSvgDataUri('http://192.168.1.24:8080/remote', 112)).toContain(
      'data:image/svg+xml'
    );

    expect(LANGUAGE_CATALOG.length).toBe(28);
    expect(resolveLanguageOption('en-US').id).toBe('en');
    expect(resolveLanguageOption('uk').coreLocale).toBe('uk');
  });
});
