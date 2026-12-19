import { describe, expect, it } from 'vitest';
import {
  COLORS,
  CSS_COLORS,
  FOCUS_TRANSITION_MS,
  LANGUAGE_CATALOG,
  RADII,
  SAFE_CONTENT_HEIGHT,
  SAFE_CONTENT_WIDTH,
  SAFE_MARGIN_H,
  SAFE_MARGIN_V,
  SPACING,
  TV_HEIGHT,
  TV_WIDTH,
  TYPOGRAPHY,
  buildFocusCardStyle,
  hexColorToRgbaNumber,
  pickFallbackPlateColor,
  resolveLanguageOption,
  rgbaNumberToCss,
} from '@tvos/ui-kit/tokens';

describe('@tvos/ui-kit tokens', () => {
  it('defines 1080p viewport and safe area constants', () => {
    expect(TV_WIDTH).toBe(1920);
    expect(TV_HEIGHT).toBe(1080);
    expect(SAFE_MARGIN_H).toBe(64);
    expect(SAFE_MARGIN_V).toBe(48);
    expect(SAFE_CONTENT_WIDTH).toBe(1792);
    expect(SAFE_CONTENT_HEIGHT).toBe(984);
    expect(FOCUS_TRANSITION_MS).toBe(140);
  });

  it('provides matching COLORS and CSS_COLORS maps', () => {
    expect(Object.keys(CSS_COLORS)).toEqual(Object.keys(COLORS));
    expect(rgbaNumberToCss(0x0b0e14ff)).toBe('#0b0e14');
    expect(rgbaNumberToCss(0x00000000)).toBe('rgba(0, 0, 0, 0)');
    expect(CSS_COLORS.accentPrimary).toBe('#a8c7fa');
    expect(CSS_COLORS.accentIce).toBe('#a8c7fa');
    expect(CSS_COLORS.bg).toBe('#0b0d11');
    expect(CSS_COLORS.canvas).toBe('#0b0d11');
    expect(CSS_COLORS.canvasAlt).toBe('#0e1117');
    expect(CSS_COLORS.surface).toBe('#161b24');
    expect(CSS_COLORS.focusRing).toBe('#ffffff');
  });

  it('defines typography, radii, spacing, and focus helpers', () => {
    expect(TYPOGRAPHY.body.fontSize).toBe(22);
    expect(TYPOGRAPHY.cardTitle.fontSize).toBe(26);
    expect(TYPOGRAPHY.sectionTitle.fontSize).toBe(34);
    expect(TYPOGRAPHY.heroTitle.fontSize).toBe(46);
    expect(RADII.md).toBeGreaterThan(0);
    expect(SPACING.sectionGap).toBe(28);

    const colorA = pickFallbackPlateColor('Channel One');
    const colorB = pickFallbackPlateColor('Channel One');
    expect(colorA).toBe(colorB);

    expect(hexColorToRgbaNumber('#00d2c6')).toBe(0x00d2c6ff);
    expect(hexColorToRgbaNumber('#11223344')).toBe(0x11223344);
    expect(hexColorToRgbaNumber('bad-hex', COLORS.accentGold)).toBe(COLORS.accentGold);

    const focusedStyle = buildFocusCardStyle(true, 14);
    expect(focusedStyle.borderRadius).toBe(18);
    expect(focusedStyle.borderWidth).toBe(3);
    expect(focusedStyle.scale).toBe(1.05);
    expect(focusedStyle.transitionMs).toBe(140);

    const blurredStyle = buildFocusCardStyle(false, 14);
    expect(blurredStyle.borderWidth).toBe(0);
    expect(blurredStyle.scale).toBe(1.0);
  });

  it('exposes 28-language LANGUAGE_CATALOG and resolves options safely', () => {
    expect(LANGUAGE_CATALOG.length).toBeGreaterThanOrEqual(25);
    expect(LANGUAGE_CATALOG.length).toBe(28);

    const ids = new Set(LANGUAGE_CATALOG.map((opt) => opt.id));
    expect(ids.size).toBe(LANGUAGE_CATALOG.length);

    for (const opt of LANGUAGE_CATALOG) {
      expect(['ru', 'uk', 'en']).toContain(opt.coreLocale);
      expect(opt.nativeName.length).toBeGreaterThan(0);
      expect(opt.englishName.length).toBeGreaterThan(0);
    }

    expect(resolveLanguageOption('uk')).toMatchObject({ id: 'uk', coreLocale: 'uk' });
    expect(resolveLanguageOption('pl')).toMatchObject({ id: 'pl', coreLocale: 'en' });
    expect(resolveLanguageOption('en-US')).toMatchObject({ id: 'en', coreLocale: 'en' });
    expect(resolveLanguageOption('ja')).toMatchObject({ id: 'ja', coreLocale: 'en' });
    expect(resolveLanguageOption('unknown-tag').coreLocale).toBe('ru');
  });
});
