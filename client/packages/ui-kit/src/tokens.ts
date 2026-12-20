import type { LocaleCode, TextStyle, ViewStyle } from '@tvos/protocol';

export const TV_WIDTH = 1920;
export const TV_HEIGHT = 1080;
export const SAFE_MARGIN = 48;
export const SAFE_MARGIN_H = 48;
export const SAFE_MARGIN_V = 48;
export const SAFE_CONTENT_WIDTH = TV_WIDTH - SAFE_MARGIN_H * 2; // 1824
export const SAFE_CONTENT_HEIGHT = TV_HEIGHT - SAFE_MARGIN_V * 2; // 984

export const MOTION = {
  focusShiftMs: 120,
  drawerExpandMs: 240,
  easing: 'cubic-bezier(0.2, 0, 0, 1)',
} as const;

export const FOCUS_TRANSITION_MS = MOTION.focusShiftMs;

export type ThemeMode = 'light' | 'dark';

export const FONT_FAMILIES = {
  headline: 'Instrument Sans',
  body: 'Plus Jakarta Sans',
  label: 'Plus Jakarta Sans',
  mono: 'Red Hat Mono',
  weights: {
    regular: 400,
    medium: 500,
    semibold: 600,
    monoRegular: 400,
  },
} as const;

/**
 * Spatial Frosted-Glass palette derived directly from Stitch DESIGN.md.
 * All reconciler colors use 0xRRGGBBAA integer format.
 */
export const LIGHT_PALETTE = {
  primary: 0x005ab3ff,
  onPrimary: 0xffffffff,
  primaryContainer: 0x0073e0ff,
  onPrimaryContainer: 0xfefcffFF,
  secondary: 0x405f91ff,
  onSecondary: 0xffffffff,
  secondaryContainer: 0xa6c4fdff,
  onSecondaryContainer: 0x315182ff,
  tertiary: 0x9a4100ff,
  onTertiary: 0xffffffff,
  tertiaryContainer: 0xc25300ff,
  onTertiaryContainer: 0xfffbffff,
  error: 0xba1a1aff,
  onError: 0xffffffff,
  errorContainer: 0xffdad6ff,
  onErrorContainer: 0x93000aff,
  background: 0xf9f9ffff,
  onBackground: 0x181c23ff,
  surface: 0xf9f9ffff,
  surfaceDim: 0xd7dae4ff,
  surfaceBright: 0xf9f9ffff,
  surfaceContainerLowest: 0xffffffff,
  surfaceContainerLow: 0xf1f3feff,
  surfaceContainer: 0xebedf8ff,
  surfaceContainerHigh: 0xe5e8f2ff,
  surfaceContainerHighest: 0xe0e2edff,
  onSurface: 0x181c23ff,
  surfaceVariant: 0xdde2f3ff,
  onSurfaceVariant: 0x414754ff,
  outline: 0x717786ff,
  outlineVariant: 0xc0c6d6ff,
  inverseSurface: 0x2d3038ff,
  inverseOnSurface: 0xeef0fbff,
  inversePrimary: 0xaac7ffff,
  shadow: 0x00000033,
  scrim: 0x00000099,
  liveBadge: 0xde3730ff,
  success: 0x15803dff,
  warning: 0xb45309ff,

  // Spatial frosted-glass alpha surfaces (~55% base, ~75% caption, ~90% focused)
  glassBase: 0xffffff8c,
  glassTonal: 0xffffff73,
  glassElevated: 0xffffffbf,
  glassFocused: 0xffffffe6,
  glassSolid: 0xffffffff,
  glassSpecular: 0xffffff99,
  glassBackdrop: 0xf1f3fe73,
  glassProgressTrack: 0xc0c6d666,
  glassSkeletonBase: 0xffffff73,
  glassSkeletonPulse: 0xffffffb3,
  inputBg: 0xffffffd9,
  inputBorder: 0x717786ff,
  focusRing: 0x005ab3ff,
  focusGlow: 0x005ab333,
} as const;

export const DARK_PALETTE = {
  primary: 0xaac7ffff,
  onPrimary: 0x003064ff,
  primaryContainer: 0x3e90ffff,
  onPrimaryContainer: 0x001e43ff,
  secondary: 0xaac7ffff,
  onSecondary: 0x083060ff,
  secondaryContainer: 0x264778ff,
  onSecondaryContainer: 0x98b6eeff,
  tertiary: 0xffb691ff,
  onTertiary: 0x552000ff,
  tertiaryContainer: 0xeb6a12ff,
  onTertiaryContainer: 0x391300ff,
  error: 0xffb4abff,
  onError: 0x690005ff,
  errorContainer: 0x93000aff,
  onErrorContainer: 0xffdad6ff,
  background: 0x10131bff,
  onBackground: 0xe0e2edff,
  surface: 0x10131bff,
  surfaceDim: 0x10131bff,
  surfaceBright: 0x363941ff,
  surfaceContainerLowest: 0x0b0e15ff,
  surfaceContainerLow: 0x181c23ff,
  surfaceContainer: 0x1c2027ff,
  surfaceContainerHigh: 0x262a32ff,
  surfaceContainerHighest: 0x31353dff,
  onSurface: 0xe0e2edff,
  surfaceVariant: 0x414754ff,
  onSurfaceVariant: 0xc0c6d6ff,
  outline: 0x8b91a0ff,
  outlineVariant: 0x414754ff,
  inverseSurface: 0xe0e2edff,
  inverseOnSurface: 0x2d3038ff,
  inversePrimary: 0x005db8ff,
  shadow: 0x00000080,
  scrim: 0x000000b8,
  liveBadge: 0xde3730ff,
  success: 0x34d399ff,
  warning: 0xf59e0bff,

  // Dark spatial frosted-glass alpha surfaces
  glassBase: 0x181c23bd,
  glassTonal: 0x1c202799,
  glassElevated: 0x262a32d9,
  glassFocused: 0x31353df2,
  glassSolid: 0xe0e2edff,
  glassSpecular: 0xffffff33,
  glassBackdrop: 0x0b0e15cc,
  glassProgressTrack: 0xffffff29,
  glassSkeletonBase: 0x1c2027b3,
  glassSkeletonPulse: 0x262a32d9,
  inputBg: 0x181c23e6,
  inputBorder: 0x8b91a0ff,
  focusRing: 0xaac7ffff,
  focusGlow: 0xaac7ff33,
} as const;

export type ThemePalette = {
  readonly [K in keyof typeof LIGHT_PALETTE]: number;
};

export function getThemePalette(theme: ThemeMode = 'light'): ThemePalette {
  return theme === 'dark' ? DARK_PALETTE : LIGHT_PALETTE;
}

/**
 * Semantic default color map (luminous Spatial Frosted-Glass light defaults
 * plus dark-mode tokens and semantic accents).
 */
export const COLORS = {
  transparent: 0x00000000,
  white: 0xffffffff,
  black: 0x000000ff,

  // Primary Spatial Frosted-Glass defaults (DESIGN.md Light)
  canvas: LIGHT_PALETTE.background,
  canvasDark: DARK_PALETTE.background,
  surface: LIGHT_PALETTE.surfaceContainerLow,
  surfaceLow: LIGHT_PALETTE.surfaceContainerLow,
  surfaceHigh: LIGHT_PALETTE.surfaceContainerHigh,
  floating: LIGHT_PALETTE.glassBase,
  glassBase: LIGHT_PALETTE.glassBase,
  glassTonal: LIGHT_PALETTE.glassTonal,
  glassElevated: LIGHT_PALETTE.glassElevated,
  glassFocused: LIGHT_PALETTE.glassFocused,
  glassSolid: LIGHT_PALETTE.glassSolid,
  glassSpecular: LIGHT_PALETTE.glassSpecular,
  modalBackdrop: LIGHT_PALETTE.scrim,

  // Text
  textPrimary: LIGHT_PALETTE.onSurface,
  textSecondary: LIGHT_PALETTE.onSurfaceVariant,
  textMuted: LIGHT_PALETTE.onSurfaceVariant,
  textOnPrimary: LIGHT_PALETTE.onPrimary,
  textInverse: LIGHT_PALETTE.inverseOnSurface,

  // Accents
  primary: LIGHT_PALETTE.primary,
  primaryContainer: LIGHT_PALETTE.primaryContainer,
  secondary: LIGHT_PALETTE.secondary,
  secondaryContainer: LIGHT_PALETTE.secondaryContainer,
  accentIce: DARK_PALETTE.primary,
  accentIceSoft: 0xaac7ff2e,
  accentGold: 0xffc857ff,
  accentGoldSoft: 0xffc8572e,

  // Semantic states (red strictly reserved for errors, live dot, and destructive actions)
  liveBadge: LIGHT_PALETTE.liveBadge,
  error: LIGHT_PALETTE.error,
  errorContainer: LIGHT_PALETTE.errorContainer,
  onErrorContainer: LIGHT_PALETTE.onErrorContainer,
  destructive: LIGHT_PALETTE.error,
  destructiveSoft: LIGHT_PALETTE.errorContainer,
  success: LIGHT_PALETTE.success,
  warning: LIGHT_PALETTE.warning,

  // Focus & Progress
  focusRing: LIGHT_PALETTE.focusRing,
  focusRingDark: DARK_PALETTE.focusRing,
  focusGlow: LIGHT_PALETTE.focusGlow,
  progressTrack: LIGHT_PALETTE.glassProgressTrack,
  progressFill: LIGHT_PALETTE.primary,
  inputBg: LIGHT_PALETTE.inputBg,
  inputBorder: LIGHT_PALETTE.inputBorder,
  skeletonBase: LIGHT_PALETTE.glassSkeletonBase,
  skeletonPulse: LIGHT_PALETTE.glassSkeletonPulse,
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

export const CSS_COLORS: Record<ColorTokenKey, string> = Object.fromEntries(
  (Object.keys(COLORS) as ColorTokenKey[]).map((key) => [
    key,
    rgbaNumberToCss(COLORS[key]),
  ])
) as Record<ColorTokenKey, string>;

export const RADII = {
  sm: 8,
  default: 12,
  md: 16,
  lg: 20,
  xl: 28,
  full: 9999,
  pill: 9999,
} as const;

export const SPACING = {
  xs: 4,
  sm: 8,
  md: 16,
  lg: 24,
  xl: 32,
  safeMargin: SAFE_MARGIN,
} as const;

export type TypographyRole =
  | 'displayMd'
  | 'headlineLg'
  | 'headlineMd'
  | 'titleMd'
  | 'bodyLg'
  | 'bodyMd'
  | 'labelLg'
  | 'labelMd'
  | 'labelSm'
  | 'monoMd';

/**
 * Typography scale aligned with DESIGN.md.
 * Note: @tvos/protocol TextStyle supports fontWeight 400 | 600 | 700,
 * so Medium 500 body/label tokens map cleanly to 400 (body) and 600 (labels/headings).
 */
export const TYPOGRAPHY: Record<TypographyRole, TextStyle> = {
  displayMd: {
    color: COLORS.textPrimary,
    fontSize: 36,
    fontWeight: 600,
  },
  headlineLg: {
    color: COLORS.textPrimary,
    fontSize: 28,
    fontWeight: 600,
  },
  headlineMd: {
    color: COLORS.textPrimary,
    fontSize: 22,
    fontWeight: 600,
  },
  titleMd: {
    color: COLORS.textPrimary,
    fontSize: 18,
    fontWeight: 600,
  },
  bodyLg: {
    color: COLORS.textPrimary,
    fontSize: 16,
    fontWeight: 400,
  },
  bodyMd: {
    color: COLORS.textSecondary,
    fontSize: 14,
    fontWeight: 400,
  },
  labelLg: {
    color: COLORS.textPrimary,
    fontSize: 15,
    fontWeight: 600,
  },
  labelMd: {
    color: COLORS.textPrimary,
    fontSize: 13,
    fontWeight: 600,
  },
  labelSm: {
    color: COLORS.textSecondary,
    fontSize: 12,
    fontWeight: 600,
  },
  monoMd: {
    color: COLORS.textPrimary,
    fontSize: 14,
    fontWeight: 400,
  },
};

export const MOBILE_TYPOGRAPHY = {
  display: { fontSize: 28, fontWeight: 600 },
  title: { fontSize: 18, fontWeight: 600 },
  body: { fontSize: 15, fontWeight: 400 },
  label: { fontSize: 13, fontWeight: 600 },
  mono: { fontSize: 13, fontWeight: 400 },
} as const;

export interface GradientStop {
  offset: string;
  color: string;
  opacity?: number;
}

const gradientUriCache = new Map<string, string>();

/**
 * Generates a smooth multi-stop SVG linear-gradient data URI for reconciler <Image> scrims.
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

/**
 * Luminous alpine twilight atmospheric backdrop for Spatial Frosted-Glass Home & Catalog.
 */
export const AMBIENT_BACKDROP_LIGHT_URI = buildLinearGradientSvgUri(
  'diagonal',
  [
    { offset: '0%', color: '#F9F9FF', opacity: 1.0 },
    { offset: '38%', color: '#DDE2F3', opacity: 1.0 },
    { offset: '72%', color: '#A6C4FD', opacity: 0.92 },
    { offset: '100%', color: '#EBEDF8', opacity: 1.0 },
  ],
  256,
  144
);

export const AMBIENT_BACKDROP_DARK_URI = buildLinearGradientSvgUri(
  'diagonal',
  [
    { offset: '0%', color: '#10131B', opacity: 1.0 },
    { offset: '45%', color: '#181C23', opacity: 1.0 },
    { offset: '80%', color: '#264778', opacity: 0.72 },
    { offset: '100%', color: '#0B0E15', opacity: 1.0 },
  ],
  256,
  144
);

export const HERO_SCRIM_LEFT_URI = buildLinearGradientSvgUri(
  'left-to-right',
  [
    { offset: '0%', color: '#10131B', opacity: 0.88 },
    { offset: '42%', color: '#10131B', opacity: 0.56 },
    { offset: '75%', color: '#10131B', opacity: 0.16 },
    { offset: '100%', color: '#10131B', opacity: 0.0 },
  ],
  256,
  64
);

export const HERO_SCRIM_BOTTOM_URI = buildLinearGradientSvgUri(
  'bottom-to-top',
  [
    { offset: '0%', color: '#10131B', opacity: 0.92 },
    { offset: '38%', color: '#10131B', opacity: 0.52 },
    { offset: '100%', color: '#10131B', opacity: 0.0 },
  ],
  64,
  256
);

export const AMBIENT_TOP_SCRIM_URI = buildLinearGradientSvgUri(
  'top-to-bottom',
  [
    { offset: '0%', color: '#10131B', opacity: 0.55 },
    { offset: '100%', color: '#10131B', opacity: 0.0 },
  ],
  64,
  128
);

export const AMBIENT_BOTTOM_SCRIM_URI = buildLinearGradientSvgUri(
  'bottom-to-top',
  [
    { offset: '0%', color: '#10131B', opacity: 0.72 },
    { offset: '48%', color: '#10131B', opacity: 0.34 },
    { offset: '100%', color: '#10131B', opacity: 0.0 },
  ],
  64,
  256
);

const FALLBACK_PALETTE = [
  0x005ab3ff,
  0x405f91ff,
  0x264778ff,
  0x315182ff,
  0x0073e0ff,
  0x414754ff,
  0x1c2027ff,
  0x9a4100ff,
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
  fallback: number = COLORS.primary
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
    borderRadius: baseRadius,
    borderWidth: focused ? 3 : 0,
    borderColor: focused ? ringColor : COLORS.transparent,
    scale: focused ? 1.03 : 1.0,
    opacity: focused ? 1.0 : 0.96,
    transitionMs: MOTION.focusShiftMs,
  };
}

export function buildFocusCardStyle(
  focused: boolean,
  baseRadius: number,
  extra?: ViewStyle,
  ringColor: number = COLORS.focusRing
): ViewStyle {
  return {
    ...extra,
    borderRadius: baseRadius,
    borderWidth: focused ? 3 : 0,
    borderColor: focused ? ringColor : COLORS.transparent,
    scale: focused ? 1.04 : 1.0,
    opacity: focused ? 1.0 : 0.94,
    transitionMs: MOTION.focusShiftMs,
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
