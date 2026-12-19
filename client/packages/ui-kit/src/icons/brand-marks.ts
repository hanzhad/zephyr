/**
 * Crisp multi-color vector brand emblems (96x96 viewBox).
 * Provider-agnostic semantic names so @tvos/ui-kit stays 100% pure.
 */
export type BrandMarkName =
  | 'live-tv'
  | 'video-stream'
  | 'cast'
  | 'settings'
  | 'cinema'
  | 'media-stick';

export const BRAND_MARK_NAMES: readonly BrandMarkName[] = [
  'live-tv',
  'video-stream',
  'cast',
  'settings',
  'cinema',
  'media-stick',
] as const;

const BRAND_MARK_BODIES: Record<BrandMarkName, string> = {
  // Vibrant cinema/live-TV streaming emblem: coral-magenta gradient rounded screen + crisp white play wave
  'live-tv':
    '<defs><linearGradient id="ltv" x1="0%" y1="0%" x2="100%" y2="100%"><stop offset="0%" stop-color="#FF4B6E"/><stop offset="52%" stop-color="#E11D48"/><stop offset="100%" stop-color="#7C3AED"/></linearGradient></defs>' +
    '<rect x="8" y="14" width="80" height="62" rx="18" fill="url(#ltv)"/>' +
    '<path d="M39 32.5L63 45 39 57.5z" fill="#FFFFFF"/>' +
    '<path d="M30 82h36" stroke="#A8C7FA" stroke-width="5" stroke-linecap="round"/>' +
    '<circle cx="74" cy="26" r="5" fill="#FFC857"/>',

  // Iconic video-streams emblem: crisp red rounded play badge + white center triangle
  'video-stream':
    '<defs><linearGradient id="vs" x1="0%" y1="0%" x2="100%" y2="100%"><stop offset="0%" stop-color="#FF2E2E"/><stop offset="100%" stop-color="#D90429"/></linearGradient></defs>' +
    '<rect x="8" y="18" width="80" height="60" rx="18" fill="url(#vs)"/>' +
    '<path d="M40 34.5L64 48 40 61.5z" fill="#FFFFFF"/>',

  // AirPlay / Cast emblem: frosted display frame + crisp ice-blue wireless broadcast triangle & arcs
  cast:
    '<defs><linearGradient id="cst" x1="0%" y1="0%" x2="100%" y2="100%"><stop offset="0%" stop-color="#A8C7FA"/><stop offset="100%" stop-color="#60A5FA"/></linearGradient></defs>' +
    '<path d="M16 58V28a8 8 0 0 1 8-8h48a8 8 0 0 1 8 8v30a8 8 0 0 1-8 8h-10" fill="none" stroke="#F5F7FA" stroke-width="5.5" stroke-linecap="round" stroke-linejoin="round"/>' +
    '<path d="M48 56L31 78h34z" fill="url(#cst)"/>' +
    '<path d="M22 66a10 10 0 0 1 10 10M22 54a22 22 0 0 1 22 22" fill="none" stroke="#A8C7FA" stroke-width="4.5" stroke-linecap="round" opacity="0.65"/>',

  // Precision machined settings gear emblem
  settings:
    '<defs><linearGradient id="stg" x1="0%" y1="0%" x2="100%" y2="100%"><stop offset="0%" stop-color="#F5F7FA"/><stop offset="100%" stop-color="#9CA4B4"/></linearGradient></defs>' +
    '<g fill="none" stroke="url(#stg)" stroke-width="6" stroke-linejoin="round">' +
    '<circle cx="48" cy="48" r="14"/>' +
    '<path d="M48 16v8M48 72v8M16 48h8M72 48h8M25.4 25.4l5.6 5.6M65 65l5.6 5.6M70.6 25.4L65 31M31 65l-5.6 5.6" stroke-linecap="round"/>' +
    '<circle cx="48" cy="48" r="24" stroke-dasharray="10 8.85"/>' +
    '</g>',

  // Cinema film reel / clapper emblem
  cinema:
    '<defs><linearGradient id="cin" x1="0%" y1="0%" x2="100%" y2="100%"><stop offset="0%" stop-color="#FFC857"/><stop offset="100%" stop-color="#F59E0B"/></linearGradient></defs>' +
    '<rect x="12" y="18" width="72" height="60" rx="14" fill="none" stroke="url(#cin)" stroke-width="5.5"/>' +
    '<path d="M26 18v60M70 18v60M12 38h14M70 38h14M12 58h14M70 58h14" stroke="#F5F7FA" stroke-width="4.5" opacity="0.75"/>' +
    '<path d="M42 37L58 48 42 59z" fill="#FFFFFF"/>',

  // Minimal Media Stick device mark
  'media-stick':
    '<defs><linearGradient id="ms" x1="0%" y1="0%" x2="100%" y2="100%"><stop offset="0%" stop-color="#A8C7FA"/><stop offset="100%" stop-color="#38BDF8"/></linearGradient></defs>' +
    '<rect x="12" y="12" width="72" height="72" rx="20" fill="#1C2432" stroke="url(#ms)" stroke-width="4"/>' +
    '<path d="M39 33L63 48 39 63z" fill="url(#ms)"/>',
};

export function getBrandMarkSvgString(name: BrandMarkName, size = 96): string {
  const safeSize = Math.max(16, Math.round(size));
  const body = BRAND_MARK_BODIES[name] ?? BRAND_MARK_BODIES['media-stick'];
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${safeSize}" height="${safeSize}" viewBox="0 0 96 96">${body}</svg>`;
}

const brandMarkUriCache = new Map<string, string>();

export function getBrandMarkDataUri(name: BrandMarkName, size = 96): string {
  const safeSize = Math.max(16, Math.round(size));
  const key = `${name}|${safeSize}`;
  const cached = brandMarkUriCache.get(key);
  if (cached) return cached;

  const svg = getBrandMarkSvgString(name, safeSize);
  const uri = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
  brandMarkUriCache.set(key, uri);
  return uri;
}
