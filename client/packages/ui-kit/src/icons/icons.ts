import { COLORS, rgbaNumberToCss } from '../tokens.js';

/**
 * Pure vector SVG icon definitions (24x24 viewBox, crisp stroke=2 / fill shapes).
 * Provider-agnostic & DOM-free: produces both SVG data-URIs (Canvas <Image>)
 * and inline SVG markup strings (Web / Phone Remote).
 */
const ICON_BODIES = {
  search:
    '<circle cx="11" cy="11" r="7" fill="none" stroke="COLOR" stroke-width="2.2"/><path d="M20 20l-3.8-3.8" fill="none" stroke="COLOR" stroke-width="2.2" stroke-linecap="round"/>',
  home:
    '<path d="M3 10.5L12 3l9 7.5V20a1 1 0 0 1-1 1h-5.5v-6.5h-5V21H4a1 1 0 0 1-1-1z" fill="none" stroke="COLOR" stroke-width="2" stroke-linejoin="round"/>',
  tv:
    '<rect x="2.5" y="5" width="19" height="13" rx="2.5" fill="none" stroke="COLOR" stroke-width="2"/><path d="M8 21h8M12 18v3" fill="none" stroke="COLOR" stroke-width="2" stroke-linecap="round"/>',
  movies:
    '<rect x="3" y="4" width="18" height="16" rx="2" fill="none" stroke="COLOR" stroke-width="2"/><path d="M7 4v16M17 4v16M3 9h4M17 9h4M3 15h4M17 15h4M7 12h10" fill="none" stroke="COLOR" stroke-width="1.8"/>',
  series:
    '<rect x="3" y="7" width="14" height="12" rx="2" fill="none" stroke="COLOR" stroke-width="2"/><path d="M7 7V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2h-2" fill="none" stroke="COLOR" stroke-width="2" stroke-linecap="round"/>',
  shows:
    '<path d="M12 3l2.6 5.4 6 .8-4.3 4.2 1 6-5.3-2.8L6.7 19.4l1-6L3.4 9.2l6-.8z" fill="none" stroke="COLOR" stroke-width="2" stroke-linejoin="round"/>',
  play:
    '<path d="M6.5 4.8l12.5 7.2-12.5 7.2z" fill="COLOR"/>',
  pause:
    '<rect x="6" y="4.5" width="4" height="15" rx="1.2" fill="COLOR"/><rect x="14" y="4.5" width="4" height="15" rx="1.2" fill="COLOR"/>',
  resume:
    '<circle cx="12" cy="12" r="9" fill="none" stroke="COLOR" stroke-width="2"/><path d="M10 8.5l6 3.5-6 3.5z" fill="COLOR"/>',
  replay:
    '<path d="M4.5 12a7.5 7.5 0 1 0 2.2-5.3L4.5 9" fill="none" stroke="COLOR" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"/><path d="M4.5 4.5V9H9" fill="none" stroke="COLOR" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"/>',
  rewind15:
    '<path d="M11 6.5L5 12l6 5.5V6.5zM19 6.5L13 12l6 5.5V6.5z" fill="COLOR"/>',
  forward60:
    '<path d="M5 6.5L11 12l-6 5.5V6.5zM13 6.5L19 12l-6 5.5V6.5z" fill="COLOR"/>',
  star:
    '<path d="M12 3.2l2.7 5.5 6.1.9-4.4 4.3 1 6.1L12 17.1 6.6 20l1-6.1-4.4-4.3 6.1-.9z" fill="none" stroke="COLOR" stroke-width="2" stroke-linejoin="round"/>',
  starFilled:
    '<path d="M12 3.2l2.7 5.5 6.1.9-4.4 4.3 1 6.1L12 17.1 6.6 20l1-6.1-4.4-4.3 6.1-.9z" fill="COLOR"/>',
  subscriptions:
    '<rect x="3" y="9" width="18" height="12" rx="2" fill="none" stroke="COLOR" stroke-width="2"/><path d="M6 6h12M8.5 3h7" fill="none" stroke="COLOR" stroke-width="2" stroke-linecap="round"/><path d="M10.5 12.5l4.5 2.5-4.5 2.5z" fill="COLOR"/>',
  watchLater:
    '<circle cx="12" cy="12" r="9" fill="none" stroke="COLOR" stroke-width="2"/><path d="M12 7.5V12l3.2 2" fill="none" stroke="COLOR" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>',
  clock:
    '<circle cx="12" cy="12" r="9" fill="none" stroke="COLOR" stroke-width="2"/><path d="M12 7.5V12l3.2 2" fill="none" stroke="COLOR" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>',
  history:
    '<path d="M3.5 12a8.5 8.5 0 1 0 2.5-6L3.5 8.5" fill="none" stroke="COLOR" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/><path d="M3.5 4v4.5H8" fill="none" stroke="COLOR" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/><path d="M12 8v4.2l2.8 1.8" fill="none" stroke="COLOR" stroke-width="2" stroke-linecap="round"/>',
  playlists:
    '<path d="M4 6h12M4 11h12M4 16h8" fill="none" stroke="COLOR" stroke-width="2.1" stroke-linecap="round"/><path d="M16 14.5l4.5 2.8-4.5 2.8z" fill="COLOR"/>',
  trending:
    '<path d="M3 17l6-6 4 4 8-8" fill="none" stroke="COLOR" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"/><path d="M15 7h6v6" fill="none" stroke="COLOR" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"/>',
  cast:
    '<path d="M3 7.5V6a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2h-4.5" fill="none" stroke="COLOR" stroke-width="2" stroke-linecap="round"/><path d="M3 19.5h.01M3 15.5a4 4 0 0 1 4 4M3 11.5a8 8 0 0 1 8 8" fill="none" stroke="COLOR" stroke-width="2" stroke-linecap="round"/>',
  settings:
    '<circle cx="12" cy="12" r="3.2" fill="none" stroke="COLOR" stroke-width="2"/><path d="M19.4 15a1.6 1.6 0 0 0 .3 1.8l.1.1a2 2 0 0 1-2.8 2.8l-.1-.1a1.6 1.6 0 0 0-1.8-.3 1.6 1.6 0 0 0-1 1.5V21a2 2 0 0 1-4 0v-.2a1.6 1.6 0 0 0-1-1.5 1.6 1.6 0 0 0-1.8.3l-.1.1a2 2 0 0 1-2.8-2.8l.1-.1a1.6 1.6 0 0 0 .3-1.8 1.6 1.6 0 0 0-1.5-1H3a2 2 0 0 1 0-4h.2a1.6 1.6 0 0 0 1.5-1 1.6 1.6 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.6 1.6 0 0 0 1.8.3h.1a1.6 1.6 0 0 0 1-1.5V3a2 2 0 0 1 4 0v.2a1.6 1.6 0 0 0 1 1.5 1.6 1.6 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.6 1.6 0 0 0-.3 1.8v.1a1.6 1.6 0 0 0 1.5 1H21a2 2 0 0 1 0 4h-.2a1.6 1.6 0 0 0-1.4 1z" fill="none" stroke="COLOR" stroke-width="1.8" stroke-linejoin="round"/>',
  network:
    '<circle cx="12" cy="12" r="9" fill="none" stroke="COLOR" stroke-width="2"/><path d="M3.5 12h17M12 3a13 13 0 0 1 0 18M12 3a13 13 0 0 0 0 18" fill="none" stroke="COLOR" stroke-width="1.8"/>',
  wifi:
    '<path d="M2.5 8.8a13.5 13.5 0 0 1 19 0M6 12.5a8.5 8.5 0 0 1 12 0M9.4 16a3.8 3.8 0 0 1 5.2 0" fill="none" stroke="COLOR" stroke-width="2.1" stroke-linecap="round"/><circle cx="12" cy="19.3" r="1.4" fill="COLOR"/>',
  ethernet:
    '<rect x="3" y="4" width="18" height="16" rx="2.5" fill="none" stroke="COLOR" stroke-width="2"/><path d="M7 10h10v6H7zM9 10V7M12 10V7M15 10V7" fill="none" stroke="COLOR" stroke-width="1.8" stroke-linecap="round"/>',
  volumeUp:
    '<path d="M4 9.5h4l5-4.2v13.4L8 14.5H4z" fill="none" stroke="COLOR" stroke-width="2" stroke-linejoin="round"/><path d="M16.5 8.8a4.5 4.5 0 0 1 0 6.4M19.2 6.2a8.2 8.2 0 0 1 0 11.6" fill="none" stroke="COLOR" stroke-width="2" stroke-linecap="round"/>',
  volumeDown:
    '<path d="M4 9.5h4l5-4.2v13.4L8 14.5H4z" fill="none" stroke="COLOR" stroke-width="2" stroke-linejoin="round"/><path d="M16.5 9a4.2 4.2 0 0 1 0 6" fill="none" stroke="COLOR" stroke-width="2" stroke-linecap="round"/>',
  mute:
    '<path d="M4 9.5h4l5-4.2v13.4L8 14.5H4z" fill="none" stroke="COLOR" stroke-width="2" stroke-linejoin="round"/><path d="M16.5 9.5l5 5M21.5 9.5l-5 5" fill="none" stroke="COLOR" stroke-width="2.1" stroke-linecap="round"/>',
  language:
    '<circle cx="12" cy="12" r="9" fill="none" stroke="COLOR" stroke-width="2"/><path d="M3.2 9h17.6M3.2 15h17.6M12 3a12 12 0 0 1 0 18M12 3a12 12 0 0 0 0 18" fill="none" stroke="COLOR" stroke-width="1.7"/>',
  accounts:
    '<circle cx="12" cy="8.2" r="3.8" fill="none" stroke="COLOR" stroke-width="2"/><path d="M4.5 20a7.5 7.5 0 0 1 15 0" fill="none" stroke="COLOR" stroke-width="2" stroke-linecap="round"/>',
  power:
    '<path d="M12 3v8.5" fill="none" stroke="COLOR" stroke-width="2.2" stroke-linecap="round"/><path d="M6.8 6.4a8 8 0 1 0 10.4 0" fill="none" stroke="COLOR" stroke-width="2.2" stroke-linecap="round"/>',
  menu:
    '<path d="M4 7h16M4 12h16M4 17h16" fill="none" stroke="COLOR" stroke-width="2.2" stroke-linecap="round"/>',
  chevronLeft:
    '<path d="M15 5.5L8.5 12 15 18.5" fill="none" stroke="COLOR" stroke-width="2.3" stroke-linecap="round" stroke-linejoin="round"/>',
  chevronRight:
    '<path d="M9 5.5L15.5 12 9 18.5" fill="none" stroke="COLOR" stroke-width="2.3" stroke-linecap="round" stroke-linejoin="round"/>',
  chevronUp:
    '<path d="M5.5 15L12 8.5 18.5 15" fill="none" stroke="COLOR" stroke-width="2.3" stroke-linecap="round" stroke-linejoin="round"/>',
  chevronDown:
    '<path d="M5.5 9L12 15.5 18.5 9" fill="none" stroke="COLOR" stroke-width="2.3" stroke-linecap="round" stroke-linejoin="round"/>',
  check:
    '<path d="M4.8 12.5l4.8 4.8 9.6-9.8" fill="none" stroke="COLOR" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"/>',
  close:
    '<path d="M6 6l12 12M18 6L6 18" fill="none" stroke="COLOR" stroke-width="2.3" stroke-linecap="round"/>',
  back:
    '<path d="M19 12H5.5M11.5 6L5.5 12l6 6" fill="none" stroke="COLOR" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"/>',
  guide:
    '<rect x="3" y="4" width="18" height="16" rx="2" fill="none" stroke="COLOR" stroke-width="2"/><path d="M3 9h18M8.5 9v11M13 13h5M13 16.5h4" fill="none" stroke="COLOR" stroke-width="1.9" stroke-linecap="round"/>',
  archive:
    '<path d="M4 5h16v4H4zM5.5 9v10a1.5 1.5 0 0 0 1.5 1.5h10a1.5 1.5 0 0 0 1.5-1.5V9" fill="none" stroke="COLOR" stroke-width="2" stroke-linejoin="round"/><path d="M9.5 13.5h5" fill="none" stroke="COLOR" stroke-width="2" stroke-linecap="round"/>',
  remote:
    '<rect x="7" y="2.5" width="10" height="19" rx="3" fill="none" stroke="COLOR" stroke-width="2"/><circle cx="12" cy="8.5" r="2.2" fill="none" stroke="COLOR" stroke-width="1.8"/><circle cx="10" cy="14" r="1" fill="COLOR"/><circle cx="14" cy="14" r="1" fill="COLOR"/><circle cx="10" cy="17.5" r="1" fill="COLOR"/><circle cx="14" cy="17.5" r="1" fill="COLOR"/>',
  keyboard:
    '<rect x="2.5" y="5.5" width="19" height="13" rx="2" fill="none" stroke="COLOR" stroke-width="2"/><path d="M6 9.5h1.5M9.5 9.5h1.5M13 9.5h1.5M16.5 9.5H18M6 12.5h1.5M9.5 12.5h1.5M13 12.5h1.5M16.5 12.5H18M7.5 15.5h9" fill="none" stroke="COLOR" stroke-width="2" stroke-linecap="round"/>',
  camera:
    '<path d="M4 7.5h3l1.6-2h6.8l1.6 2h3a1.5 1.5 0 0 1 1.5 1.5v9a1.5 1.5 0 0 1-1.5 1.5H4A1.5 1.5 0 0 1 2.5 18V9A1.5 1.5 0 0 1 4 7.5z" fill="none" stroke="COLOR" stroke-width="2" stroke-linejoin="round"/><circle cx="12" cy="13" r="3.2" fill="none" stroke="COLOR" stroke-width="2"/>',
  info:
    '<circle cx="12" cy="12" r="9" fill="none" stroke="COLOR" stroke-width="2"/><path d="M12 11v5.5" fill="none" stroke="COLOR" stroke-width="2.1" stroke-linecap="round"/><circle cx="12" cy="7.8" r="1.2" fill="COLOR"/>',
  error:
    '<circle cx="12" cy="12" r="9" fill="none" stroke="COLOR" stroke-width="2"/><path d="M12 7.5v5.5" fill="none" stroke="COLOR" stroke-width="2.2" stroke-linecap="round"/><circle cx="12" cy="16.4" r="1.2" fill="COLOR"/>',
  film:
    '<rect x="3" y="4" width="18" height="16" rx="2.5" fill="none" stroke="COLOR" stroke-width="2"/><path d="M9.8 9.2l5.4 2.8-5.4 2.8z" fill="COLOR"/>',
  bookmark:
    '<path d="M6 4.5A1.5 1.5 0 0 1 7.5 3h9A1.5 1.5 0 0 1 18 4.5V21l-6-4-6 4z" fill="none" stroke="COLOR" stroke-width="2" stroke-linejoin="round"/>',
  bookmarkAdded:
    '<path d="M6 4.5A1.5 1.5 0 0 1 7.5 3h9A1.5 1.5 0 0 1 18 4.5V21l-6-4-6 4z" fill="none" stroke="COLOR" stroke-width="2" stroke-linejoin="round"/><path d="M9.2 10.5l2 2 3.8-4" fill="none" stroke="COLOR" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>',
  heart:
    '<path d="M12 20s-7.5-4.6-7.5-10A4.3 4.3 0 0 1 12 6.8 4.3 4.3 0 0 1 19.5 10C19.5 15.4 12 20 12 20z" fill="none" stroke="COLOR" stroke-width="2" stroke-linejoin="round"/>',
  heartFilled:
    '<path d="M12 20s-7.5-4.6-7.5-10A4.3 4.3 0 0 1 12 6.8 4.3 4.3 0 0 1 19.5 10C19.5 15.4 12 20 12 20z" fill="COLOR"/>',
  sports:
    '<circle cx="12" cy="12" r="9" fill="none" stroke="COLOR" stroke-width="2"/><path d="M12 3v18M3 12h18M5.8 5.8c2.6 2.5 2.6 9.9 0 12.4M18.2 5.8c-2.6 2.5-2.6 9.9 0 12.4" fill="none" stroke="COLOR" stroke-width="1.8"/>',
  book:
    '<path d="M4 5.5A2.5 2.5 0 0 1 6.5 3H12v17H6.5A2.5 2.5 0 0 0 4 22zM20 5.5A2.5 2.5 0 0 0 17.5 3H12v17h5.5a2.5 2.5 0 0 1 2.5 2z" fill="none" stroke="COLOR" stroke-width="2" stroke-linejoin="round"/>',
  subtitles:
    '<rect x="3" y="5" width="18" height="14" rx="2.5" fill="none" stroke="COLOR" stroke-width="2"/><path d="M7 11.5h4M13 11.5h4M7 15h6M15 15h2" fill="none" stroke="COLOR" stroke-width="2" stroke-linecap="round"/>',
  backspace:
    '<path d="M9.5 5.5h9.5a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H9.5L4 12z" fill="none" stroke="COLOR" stroke-width="2" stroke-linejoin="round"/><path d="M12.5 9.5l4 5M16.5 9.5l-4 5" fill="none" stroke="COLOR" stroke-width="2" stroke-linecap="round"/>',
  refresh:
    '<path d="M20 12a8 8 0 1 1-2.3-5.6L20 8.5" fill="none" stroke="COLOR" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/><path d="M20 4v4.5h-4.5" fill="none" stroke="COLOR" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>',
} as const;

export type CanonicalIconName = keyof typeof ICON_BODIES;

const ICON_ALIASES: Record<string, CanonicalIconName> = {
  'star-filled': 'starFilled',
  'rewind-15': 'rewind15',
  'forward-60': 'forward60',
  'watch-later': 'watchLater',
  playlist: 'playlists',
  volume: 'volumeUp',
  'volume-up': 'volumeUp',
  'volume-down': 'volumeDown',
  'chevron-left': 'chevronLeft',
  'chevron-right': 'chevronRight',
  'chevron-up': 'chevronUp',
  'chevron-down': 'chevronDown',
};

export type IconName = CanonicalIconName | keyof typeof ICON_ALIASES;

export const ICON_NAMES: readonly CanonicalIconName[] = Object.keys(
  ICON_BODIES
) as CanonicalIconName[];

export function resolveIconName(name: string): CanonicalIconName | null {
  if (name in ICON_BODIES) {
    return name as CanonicalIconName;
  }
  if (name in ICON_ALIASES) {
    return ICON_ALIASES[name];
  }
  return null;
}

export function isIconName(value: string): value is IconName {
  return resolveIconName(value) !== null;
}

function normalizeSvgColor(color?: string | number): string {
  if (typeof color === 'number') {
    return rgbaNumberToCss(color);
  }
  if (typeof color === 'string' && color.trim().length > 0) {
    return color.trim();
  }
  return rgbaNumberToCss(COLORS.textPrimary);
}

/**
 * Returns the inner SVG markup for a 24x24 icon (suitable for inline <svg> in Web apps).
 */
export function getIconSvgBody(
  name: IconName,
  color: string | number = 'currentColor'
): string {
  const canonical = resolveIconName(name) ?? 'info';
  const cssColor = normalizeSvgColor(color);
  return ICON_BODIES[canonical].replace(/COLOR/g, cssColor);
}

/**
 * Returns a complete standalone SVG string with explicit width/height for Canvas or Web.
 */
export function getIconSvgString(
  name: IconName,
  color: string | number = COLORS.textPrimary,
  size = 24
): string {
  const safeSize = Math.max(8, Math.round(size));
  const body = getIconSvgBody(name, color);
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${safeSize}" height="${safeSize}" viewBox="0 0 24 24">${body}</svg>`;
}

const iconDataUriCache = new Map<string, string>();

/**
 * Returns a memoized `data:image/svg+xml` URI for CanvasBackend `<Image src={...} />` and Web.
 */
export function getIconDataUri(
  name: IconName,
  color: string | number = COLORS.textPrimary,
  size = 24
): string {
  const canonical = resolveIconName(name) ?? 'info';
  const cssColor = normalizeSvgColor(color);
  const safeSize = Math.max(8, Math.round(size));
  const cacheKey = `${canonical}|${cssColor}|${safeSize}`;
  const cached = iconDataUriCache.get(cacheKey);
  if (cached) return cached;

  const svg = getIconSvgString(canonical, cssColor, safeSize);
  const uri = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
  iconDataUriCache.set(cacheKey, uri);
  return uri;
}
