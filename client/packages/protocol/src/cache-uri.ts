const CACHE_SCHEME = 'cache://';

interface PalettePair {
  bg1: string;
  bg2: string;
  accent: string;
}

const PALETTE: readonly PalettePair[] = [
  { bg1: '#152238', bg2: '#0B1320', accent: '#00D2C6' },
  { bg1: '#231942', bg2: '#120D24', accent: '#FFC857' },
  { bg1: '#1B2A4A', bg2: '#0E172B', accent: '#38BDF8' },
  { bg1: '#2D1B2E', bg2: '#160D17', accent: '#FB7185' },
  { bg1: '#142B27', bg2: '#0A1715', accent: '#34D399' },
  { bg1: '#2B2118', bg2: '#17110C', accent: '#F59E0B' },
  { bg1: '#1E243B', bg2: '#0F1322', accent: '#A78BFA' },
  { bg1: '#2B1920', bg2: '#160B10', accent: '#FF3D3D' },
];

function hashString(input: string): number {
  let hash = 2166136261;
  for (let i = 0; i < input.length; i += 1) {
    hash ^= input.charCodeAt(i);
    hash = Math.imul(hash, 16777619);
  }
  return hash >>> 0;
}

function escapeXml(text: string): string {
  return text
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&apos;');
}

function labelFromId(rawId: string): string {
  const withoutExt = rawId.replace(/\.(webp|png|jpe?g|svg)$/i, '');
  const cleaned = withoutExt
    .replace(/^(ch|vod|show|yt|ep)_/i, '')
    .replace(/[_-]+/g, ' ')
    .trim();
  const base = cleaned || withoutExt || 'TV';
  return base.slice(0, 12).toUpperCase();
}

function monogramFromLabel(label: string): string {
  const words = label.split(/\s+/).filter(Boolean);
  if (words.length >= 2) {
    return `${words[0][0]}${words[1][0]}`.toUpperCase();
  }
  return label.slice(0, 3).toUpperCase();
}

function buildLogoSvg(id: string, pair: PalettePair): string {
  const label = escapeXml(monogramFromLabel(labelFromId(id)));
  return (
    `<svg xmlns="http://www.w3.org/2000/svg" width="160" height="90" viewBox="0 0 160 90">` +
    `<defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1">` +
    `<stop offset="0%" stop-color="${pair.bg1}"/>` +
    `<stop offset="100%" stop-color="${pair.bg2}"/>` +
    `</linearGradient></defs>` +
    `<rect width="160" height="90" rx="14" fill="url(#g)"/>` +
    `<rect x="2" y="2" width="156" height="86" rx="12" fill="none" stroke="${pair.accent}" stroke-opacity="0.45" stroke-width="2"/>` +
    `<circle cx="30" cy="45" r="10" fill="${pair.accent}" fill-opacity="0.22"/>` +
    `<circle cx="30" cy="45" r="4" fill="${pair.accent}"/>` +
    `<text x="92" y="53" text-anchor="middle" font-family="system-ui,sans-serif" font-size="26" font-weight="700" fill="#F2F3F5">${label}</text>` +
    `</svg>`
  );
}

function buildPosterSvg(id: string, pair: PalettePair): string {
  const label = escapeXml(labelFromId(id));
  return (
    `<svg xmlns="http://www.w3.org/2000/svg" width="300" height="450" viewBox="0 0 300 450">` +
    `<defs><linearGradient id="g" x1="0" y1="0" x2="0.8" y2="1">` +
    `<stop offset="0%" stop-color="${pair.bg1}"/>` +
    `<stop offset="100%" stop-color="${pair.bg2}"/>` +
    `</linearGradient></defs>` +
    `<rect width="300" height="450" rx="18" fill="url(#g)"/>` +
    `<circle cx="240" cy="80" r="95" fill="${pair.accent}" fill-opacity="0.14"/>` +
    `<circle cx="60" cy="340" r="110" fill="${pair.accent}" fill-opacity="0.09"/>` +
    `<rect x="24" y="346" width="64" height="5" rx="2.5" fill="${pair.accent}"/>` +
    `<text x="24" y="392" font-family="system-ui,sans-serif" font-size="24" font-weight="700" fill="#F2F3F5">${label}</text>` +
    `</svg>`
  );
}

function buildThumbSvg(id: string, pair: PalettePair): string {
  const label = escapeXml(labelFromId(id));
  return (
    `<svg xmlns="http://www.w3.org/2000/svg" width="320" height="180" viewBox="0 0 320 180">` +
    `<defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1">` +
    `<stop offset="0%" stop-color="${pair.bg1}"/>` +
    `<stop offset="100%" stop-color="${pair.bg2}"/>` +
    `</linearGradient></defs>` +
    `<rect width="320" height="180" rx="14" fill="url(#g)"/>` +
    `<circle cx="265" cy="36" r="64" fill="${pair.accent}" fill-opacity="0.16"/>` +
    `<rect x="20" y="128" width="44" height="4" rx="2" fill="${pair.accent}"/>` +
    `<text x="20" y="156" font-family="system-ui,sans-serif" font-size="18" font-weight="700" fill="#F2F3F5">${label}</text>` +
    `</svg>`
  );
}

export function resolveCacheUri(uri: string, baseHttpUrl?: string): string {
  if (!uri) {
    return '';
  }

  if (
    uri.startsWith('http://') ||
    uri.startsWith('https://') ||
    uri.startsWith('data:') ||
    uri.startsWith('blob:')
  ) {
    return uri;
  }

  if (!uri.startsWith(CACHE_SCHEME)) {
    return uri;
  }

  const rawPath = uri.slice(CACHE_SCHEME.length).replace(/^\/+/, '');
  if (!rawPath) {
    return '';
  }

  if (baseHttpUrl && baseHttpUrl.trim().length > 0) {
    const cleanBase = baseHttpUrl.trim().replace(/\/+$/, '');
    return `${cleanBase}/cache/${rawPath}`;
  }

  const slashIdx = rawPath.indexOf('/');
  const kind = slashIdx === -1 ? 'thumb' : rawPath.slice(0, slashIdx).toLowerCase();
  const id = slashIdx === -1 ? rawPath : rawPath.slice(slashIdx + 1);
  const pair = PALETTE[hashString(`${kind}/${id}`) % PALETTE.length];

  let svg: string;
  if (kind === 'logo') {
    svg = buildLogoSvg(id, pair);
  } else if (kind === 'poster') {
    svg = buildPosterSvg(id, pair);
  } else {
    svg = buildThumbSvg(id, pair);
  }

  return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
}
