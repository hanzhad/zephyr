/**
 * Canonical TV design tokens for the UI workspace.
 * Targets GLES 2.0 flat-layer rendering with DejaVuSans typography
 * and ShadowQuad/layer elevation without screen-space filter passes.
 */

export const COLORS = {
  background: "#0B0E14",
  surface: "#141923",
  surfaceRaised: "#1C2331",
  surfaceOverlay: "rgba(11, 14, 20, 0.88)",
  border: "#2A3346",
  borderSubtle: "#1F2636",
  textPrimary: "#F2F5FA",
  textSecondary: "#B4BDD0",
  textMuted: "#7E89A0",
  accent: "#3B82F6",
  accentStrong: "#2563EB",
  accentSoft: "rgba(59, 130, 246, 0.20)",
  focusRing: "#60A5FA",
  success: "#22C55E",
  warning: "#F59E0B",
  danger: "#EF4444",
  scrim: "rgba(0, 0, 0, 0.65)",
  transparent: "rgba(0, 0, 0, 0)",
} as const;

export const TYPOGRAPHY = {
  fontFamily: "DejaVuSans",
  fontFamilyFallback: "DejaVuSans, sans-serif",
  sizes: {
    display: 48,
    title: 34,
    heading: 26,
    body: 20,
    label: 18,
    caption: 15,
  },
  lineHeights: {
    display: 56,
    title: 42,
    heading: 34,
    body: 28,
    label: 24,
    caption: 20,
  },
  weights: {
    regular: 400,
    medium: 500,
    semibold: 600,
    bold: 700,
  },
  letterSpacing: {
    tight: -0.2,
    normal: 0,
    wide: 0.4,
  },
} as const;

export const SPACING = {
  none: 0,
  xs: 4,
  sm: 8,
  md: 16,
  lg: 24,
  xl: 32,
  xxl: 48,
  safeX: 64,
  safeY: 48,
} as const;

export const RADII = {
  none: 0,
  xs: 4,
  sm: 8,
  md: 12,
  lg: 16,
  xl: 24,
  pill: 9999,
} as const;

export const ELEVATION = {
  none: {
    zIndex: 0,
    spread: 0,
    offsetY: 0,
    shadowColor: "rgba(0, 0, 0, 0)",
    borderColor: "transparent",
  },
  card: {
    zIndex: 1,
    spread: 4,
    offsetY: 2,
    shadowColor: "rgba(0, 0, 0, 0.35)",
    borderColor: "#1F2636",
  },
  focused: {
    zIndex: 2,
    spread: 8,
    offsetY: 4,
    shadowColor: "rgba(59, 130, 246, 0.35)",
    borderColor: "#60A5FA",
  },
  overlay: {
    zIndex: 10,
    spread: 12,
    offsetY: 6,
    shadowColor: "rgba(0, 0, 0, 0.55)",
    borderColor: "#2A3346",
  },
} as const;

export type ColorToken = keyof typeof COLORS;
export type SpacingToken = keyof typeof SPACING;
export type RadiusToken = keyof typeof RADII;
export type ElevationToken = keyof typeof ELEVATION;