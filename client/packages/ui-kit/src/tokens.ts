import type { LocaleCode, TextStyle, ViewStyle } from '@tvos/protocol';

export const TV_WIDTH = 1920;
export const TV_HEIGHT = 1080;
export const SAFE_MARGIN_H = 64;
export const SAFE_MARGIN_V = 48;
export const SAFE_CONTENT_WIDTH = TV_WIDTH - SAFE_MARGIN_H * 2; // 1792
export const SAFE_CONTENT_HEIGHT = TV_HEIGHT - SAFE_MARGIN_V * 2; // 984

export const FOCUS_TRANSITION_MS = 140;

export const COLORS = {
  // Core canvas & surface ramp (Hybrid A+C: #0B0D11 cinema canvas, #0E1117 EPG/settings canvas, #161B24 tonal surfaces)
  bg: 0x0b0d11ff,
  bgDeep: 0x06080cff,
  canvas: 0x0b0d11ff,
  canvasAlt: 0x0e1117ff,
  surface: 0x161b24ff,
  surfaceHover: 0x202736ff,
  card: 0x161b24ff,
  cardGlass: 0x1c2432e6,
  elevated: 0x202736ff,
  elevatedBright: 0x2b3446ff,
  overlay: 0x0b0d11eb,
  modalBackdrop: 0x04060ae8,
  scrimTop: 0x0b0d11b8,
  scrimBottom: 0x0b0d11f2,
  scrimLeft: 0x0b0d11eb,
  skeletonBase: 0x181e28ff,
  skeletonShimmer: 0x232c3bff,
  transparent: 0x00000000,

  // Inputs (visible fill >= 1.3:1 vs canvas, visible border >= 3.0:1 vs inputBg)
  inputBg: 0x161b24ff,
  inputBorder: 0x5d6b82ff,

  // WCAG AA >= 4.5:1 text ramp
  textPrimary: 0xf5f7faff,
  textMuted: 0x9ca4b4ff,
  textDim: 0x7a8499ff,
  textDark: 0x0b0d11ff,
  white: 0xffffffff,

  // Accents: crisp white halo (Option A), muted ice-blue #A8C7FA (Option C), legacy aliases preserved
  accentIce: 0xa8c7faff,
  accentIceSoft: 0xa8c7fa29,
  accentIceSurface: 0xe8f0feff,
  accentPrimary: 0xa8c7faff,
  accentPrimarySoft: 0xa8c7fa29,
  accentGold: 0xffc857ff,
  accentGoldSoft: 0xffc8572e,
  // Red strictly reserved for errors, live dot, and destructive actions (NEVER on positive status)
  accentSignal: 0xff3d3dff,
  accentSignalSoft: 0xff3d3d2e,
  destructive: 0xef4444ff,
  destructiveSoft: 0xef44442e,

  green: 0x34d399ff,
  amber: 0xf59e0bff,
  red: 0xef4444ff,

  focusRing: 0xffffffff,
  focusGlow: 0xffffff33,
  focusBorder: 0xffffffff,
  subtleBorder: 0xffffff1f,
  progressTrack: 0xffffff24,
  progressFill: 0xa8c7faff,
} as const;

export type ColorTokenKey = keyof typeof COLORS;

export function rgbaNumberToCss(color: number): string {
  const unsigned = color >>> 0;
  const r = (unsigned >>> 24) & 0xff;
  const g = (unsigned >>> 16) & 0xff;
  const b = (unsigned >>> 8) & 0xff;
  const a = unsigned & 0xff;
  if (a === 255) {
    const hex = ((1 << 24) | (r << 16) | (g << 8) | b).toString(16).slice(1);
    return `#${hex}`;
  }
  const alpha = Number((a / 255).toFixed(3));
  return `rgba(${r}, ${g}, ${b}, ${alpha})`;
}

export const CSS_COLORS: Record<ColorTokenKey, string> = {
  bg: rgbaNumberToCss(COLORS.bg),
  bgDeep: rgbaNumberToCss(COLORS.bgDeep),
  canvas: rgbaNumberToCss(COLORS.canvas),
  canvasAlt: rgbaNumberToCss(COLORS.canvasAlt),
  surface: rgbaNumberToCss(COLORS.surface),
  surfaceHover: rgbaNumberToCss(COLORS.surfaceHover),
  card: rgbaNumberToCss(COLORS.card),
  cardGlass: rgbaNumberToCss(COLORS.cardGlass),
  elevated: rgbaNumberToCss(COLORS.elevated),
  elevatedBright: rgbaNumberToCss(COLORS.elevatedBright),
  overlay: rgbaNumberToCss(COLORS.overlay),
  modalBackdrop: rgbaNumberToCss(COLORS.modalBackdrop),
  scrimTop: rgbaNumberToCss(COLORS.scrimTop),
  scrimBottom: rgbaNumberToCss(COLORS.scrimBottom),
  scrimLeft: rgbaNumberToCss(COLORS.scrimLeft),
  skeletonBase: rgbaNumberToCss(COLORS.skeletonBase),
  skeletonShimmer: rgbaNumberToCss(COLORS.skeletonShimmer),
  transparent: rgbaNumberToCss(COLORS.transparent),
  inputBg: rgbaNumberToCss(COLORS.inputBg),
  inputBorder: rgbaNumberToCss(COLORS.inputBorder),
  textPrimary: rgbaNumberToCss(COLORS.textPrimary),
  textMuted: rgbaNumberToCss(COLORS.textMuted),
  textDim: rgbaNumberToCss(COLORS.textDim),
  textDark: rgbaNumberToCss(COLORS.textDark),
  white: rgbaNumberToCss(COLORS.white),
  accentIce: rgbaNumberToCss(COLORS.accentIce),
  accentIceSoft: rgbaNumberToCss(COLORS.accentIceSoft),
  accentIceSurface: rgbaNumberToCss(COLORS.accentIceSurface),
  accentPrimary: rgbaNumberToCss(COLORS.accentPrimary),
  accentPrimarySoft: rgbaNumberToCss(COLORS.accentPrimarySoft),
  accentGold: rgbaNumberToCss(COLORS.accentGold),
  accentGoldSoft: rgbaNumberToCss(COLORS.accentGoldSoft),
  accentSignal: rgbaNumberToCss(COLORS.accentSignal),
  accentSignalSoft: rgbaNumberToCss(COLORS.accentSignalSoft),
  destructive: rgbaNumberToCss(COLORS.destructive),
  destructiveSoft: rgbaNumberToCss(COLORS.destructiveSoft),
  green: rgbaNumberToCss(COLORS.green),
  amber: rgbaNumberToCss(COLORS.amber),
  red: rgbaNumberToCss(COLORS.red),
  focusRing: rgbaNumberToCss(COLORS.focusRing),
  focusGlow: rgbaNumberToCss(COLORS.focusGlow),
  focusBorder: rgbaNumberToCss(COLORS.focusBorder),
  subtleBorder: rgbaNumberToCss(COLORS.subtleBorder),
  progressTrack: rgbaNumberToCss(COLORS.progressTrack),
  progressFill: rgbaNumberToCss(COLORS.progressFill),
};

export const RADII = {
  xs: 8,
  sm: 10,
  md: 12,
  lg: 14,
  xl: 16,
  xxl: 20,
  modal: 24,
  pill: 22,
} as const;

export const SPACING = {
  xs: 4,
  sm: 8,
  md: 12,
  lg: 16,
  xl: 20,
  xxl: 24,
  sectionGap: 28,
  modalPadding: 32,
} as const;

export type TypographyRole =
  | 'body'
  | 'meta'
  | 'cardTitle'
  | 'rail'
  | 'chip'
  | 'sectionTitle'
  | 'heroTitle';

export const TYPOGRAPHY: Record<TypographyRole, TextStyle> = {
  body: {
    color: COLORS.textPrimary,
    fontSize: 22,
    fontWeight: 400,
  },
  meta: {
    color: COLORS.textMuted,
    fontSize: 22,
    fontWeight: 400,
  },
  cardTitle: {
    color: COLORS.textPrimary,
    fontSize: 26,
    fontWeight: 600,
  },
  rail: {
    color: COLORS.textPrimary,
    fontSize: 26,
    fontWeight: 600,
  },
  chip: {
    color: COLORS.textPrimary,
    fontSize: 24,
    fontWeight: 600,
  },
  sectionTitle: {
    color: COLORS.textPrimary,
    fontSize: 34,
    fontWeight: 700,
  },
  heroTitle: {
    color: COLORS.textPrimary,
    fontSize: 46,
    fontWeight: 700,
  },
};

export const MOBILE_TYPOGRAPHY = {
  title: { fontSize: 20, fontWeight: 700 },
  body: { fontSize: 15, fontWeight: 400 },
  chip: { fontSize: 13, fontWeight: 600 },
  meta: { fontSize: 12, fontWeight: 500 },
} as const;

export interface GradientStop {
  offset: string;
  color: string;
  opacity?: number;
}

const gradientUriCache = new Map<string, string>();

/**
 * Generates a smooth multi-stop SVG linear-gradient data URI for CanvasBackend <Image> scrims.
 */
export function buildLinearGradientSvgUri(
  direction: 'left-to-right' | 'top-to-bottom' | 'bottom-to-top' | 'diagonal',
  stops: readonly GradientStop[],
  width = 128,
  height = 128
): string {
  const key = `${direction}|${width}x${height}|${stops
    .map((s) => `${s.offset}:${s.color}:${s.opacity ?? 1}`)
    .join(',')}`;
  const cached = gradientUriCache.get(key);
  if (cached) return cached;

  const coords =
    direction === 'left-to-right'
      ? 'x1="0%" y1="0%" x2="100%" y2="0%"'
      : direction === 'top-to-bottom'
        ? 'x1="0%" y1="0%" x2="0%" y2="100%"'
        : direction === 'bottom-to-top'
          ? 'x1="0%" y1="100%" x2="0%" y2="0%"'
          : 'x1="0%" y1="0%" x2="100%" y2="100%"';

  const stopTags = stops
    .map(
      (s) =>
        `<stop offset="${s.offset}" stop-color="${s.color}" stop-opacity="${s.opacity ?? 1}"/>`
    )
    .join('');

  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}" preserveAspectRatio="none"><defs><linearGradient id="g" ${coords}>${stopTags}</linearGradient></defs><rect width="${width}" height="${height}" fill="url(#g)"/></svg>`;
  const uri = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
  gradientUriCache.set(key, uri);
  return uri;
}

export const HERO_SCRIM_LEFT_URI = buildLinearGradientSvgUri(
  'left-to-right',
  [
    { offset: '0%', color: '#0B0D11', opacity: 0.98 },
    { offset: '36%', color: '#0B0D11', opacity: 0.9 },
    { offset: '66%', color: '#0B0D11', opacity: 0.42 },
    { offset: '100%', color: '#0B0D11', opacity: 0.04 },
  ],
  256,
  64
);

export const HERO_SCRIM_BOTTOM_URI = buildLinearGradientSvgUri(
  'bottom-to-top',
  [
    { offset: '0%', color: '#0B0D11', opacity: 1.0 },
    { offset: '28%', color: '#0B0D11', opacity: 0.72 },
    { offset: '65%', color: '#0B0D11', opacity: 0.16 },
    { offset: '100%', color: '#0B0D11', opacity: 0.0 },
  ],
  64,
  256
);

export const AMBIENT_TOP_SCRIM_URI = buildLinearGradientSvgUri(
  'top-to-bottom',
  [
    { offset: '0%', color: '#0B0D11', opacity: 0.72 },
    { offset: '100%', color: '#0B0D11', opacity: 0.0 },
  ],
  64,
  128
);

export const AMBIENT_BOTTOM_SCRIM_URI = buildLinearGradientSvgUri(
  'bottom-to-top',
  [
    { offset: '0%', color: '#0B0D11', opacity: 0.96 },
    { offset: '42%', color: '#0B0D11', opacity: 0.72 },
    { offset: '100%', color: '#0B0D11', opacity: 0.0 },
  ],
  64,
  256
);

const FALLBACK_PALETTE = [
  0x1d4ed8ff,
  0x0f766eff,
  0x7c3aedff,
  0xb45309ff,
  0xbe185dff,
  0x0369a1ff,
  0x4338caff,
  0x047857ff,
] as const;

export function pickFallbackPlateColor(seed: string): number {
  let hash = 0;
  for (let i = 0; i < seed.length; i += 1) {
    hash = (hash * 31 + seed.charCodeAt(i)) >>> 0;
  }
  return FALLBACK_PALETTE[hash % FALLBACK_PALETTE.length];
}

export function hexColorToRgbaNumber(
  hex: string | undefined,
  fallback: number = COLORS.accentPrimary
): number {
  if (!hex || typeof hex !== 'string') return fallback;
  const clean = hex.trim().replace(/^#/, '');
  if (clean.length === 6 && /^[0-9a-fA-F]{6}$/.test(clean)) {
    const num = Number.parseInt(clean, 16);
    if (Number.isFinite(num)) {
      return ((num << 8) | 0xff) >>> 0;
    }
  } else if (clean.length === 8 && /^[0-9a-fA-F]{8}$/.test(clean)) {
    const num = Number.parseInt(clean, 16);
    if (Number.isFinite(num)) {
      return num >>> 0;
    }
  }
  return fallback;
}

export function buildFocusHaloStyle(
  focused: boolean,
  baseRadius: number,
  extra?: ViewStyle,
  ringColor: number = COLORS.focusRing
): ViewStyle {
  return {
    ...extra,
    borderRadius: focused ? baseRadius + 4 : baseRadius,
    borderWidth: focused ? 3 : 0,
    borderColor: focused ? ringColor : COLORS.transparent,
    scale: focused ? 1.04 : 1.0,
    opacity: focused ? 1.0 : 0.94,
    transitionMs: FOCUS_TRANSITION_MS,
  };
}

export function buildFocusCardStyle(
  focused: boolean,
  baseRadius: number,
  extra?: ViewStyle,
  accentColor: number = COLORS.focusBorder
): ViewStyle {
  return {
    ...extra,
    borderRadius: focused ? baseRadius + 4 : baseRadius,
    borderWidth: focused ? 3 : 0,
    borderColor: focused ? accentColor : COLORS.transparent,
    scale: focused ? 1.05 : 1.0,
    opacity: focused ? 1.0 : 0.92,
    transitionMs: FOCUS_TRANSITION_MS,
  };
}

export interface LanguageOption {
  id: string;
  nativeName: string;
  englishName: string;
  coreLocale: LocaleCode;
}

export const LANGUAGE_CATALOG: readonly LanguageOption[] = [
  { id: 'ru', nativeName: 'Русский', englishName: 'Russian', coreLocale: 'ru' },
  { id: 'uk', nativeName: 'Українська', englishName: 'Ukrainian', coreLocale: 'uk' },
  { id: 'en', nativeName: 'English', englishName: 'English', coreLocale: 'en' },
  { id: 'pl', nativeName: 'Polski', englishName: 'Polish', coreLocale: 'en' },
  { id: 'de', nativeName: 'Deutsch', englishName: 'German', coreLocale: 'en' },
  { id: 'fr', nativeName: 'Français', englishName: 'French', coreLocale: 'en' },
  { id: 'es', nativeName: 'Español', englishName: 'Spanish', coreLocale: 'en' },
  { id: 'it', nativeName: 'Italiano', englishName: 'Italian', coreLocale: 'en' },
  { id: 'pt', nativeName: 'Português', englishName: 'Portuguese', coreLocale: 'en' },
  { id: 'nl', nativeName: 'Nederlands', englishName: 'Dutch', coreLocale: 'en' },
  { id: 'cs', nativeName: 'Čeština', englishName: 'Czech', coreLocale: 'en' },
  { id: 'sk', nativeName: 'Slovenčina', englishName: 'Slovak', coreLocale: 'en' },
  { id: 'ro', nativeName: 'Română', englishName: 'Romanian', coreLocale: 'en' },
  { id: 'hu', nativeName: 'Magyar', englishName: 'Hungarian', coreLocale: 'en' },
  { id: 'bg', nativeName: 'Български', englishName: 'Bulgarian', coreLocale: 'en' },
  { id: 'el', nativeName: 'Ελληνικά', englishName: 'Greek', coreLocale: 'en' },
  { id: 'tr', nativeName: 'Türkçe', englishName: 'Turkish', coreLocale: 'en' },
  { id: 'sv', nativeName: 'Svenska', englishName: 'Swedish', coreLocale: 'en' },
  { id: 'no', nativeName: 'Norsk', englishName: 'Norwegian', coreLocale: 'en' },
  { id: 'da', nativeName: 'Dansk', englishName: 'Danish', coreLocale: 'en' },
  { id: 'fi', nativeName: 'Suomi', englishName: 'Finnish', coreLocale: 'en' },
  { id: 'lt', nativeName: 'Lietuvių', englishName: 'Lithuanian', coreLocale: 'en' },
  { id: 'lv', nativeName: 'Latviešu', englishName: 'Latvian', coreLocale: 'en' },
  { id: 'et', nativeName: 'Eesti', englishName: 'Estonian', coreLocale: 'en' },
  { id: 'ka', nativeName: 'ქართული', englishName: 'Georgian', coreLocale: 'en' },
  { id: 'ja', nativeName: '日本語', englishName: 'Japanese', coreLocale: 'en' },
  { id: 'ko', nativeName: '한국어', englishName: 'Korean', coreLocale: 'en' },
  { id: 'zh', nativeName: '中文', englishName: 'Chinese', coreLocale: 'en' },
] as const;

export function resolveLanguageOption(idOrLocale: string): LanguageOption {
  const normalized = idOrLocale.trim().toLowerCase();
  const exact = LANGUAGE_CATALOG.find((opt) => opt.id === normalized);
  if (exact) return exact;

  const baseTag = normalized.split(/[-_]/)[0];
  if (baseTag) {
    const byBase = LANGUAGE_CATALOG.find((opt) => opt.id === baseTag);
    if (byBase) return byBase;
  }

  return LANGUAGE_CATALOG[0];
}
