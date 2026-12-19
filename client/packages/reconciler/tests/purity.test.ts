import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

const FORBIDDEN_PROVIDER_SUBSTRINGS = [
  'sweettv',
  'sweet_tv',
  'sweet-tv',
  'sweet.tv',
  'youtube',
  'ytkeys',
  'hdrezka',
  'kodi',
  'netflix',
  'jellyfin',
  'plex'
];

function collectTsFiles(dir: string, out: string[] = []): string[] {
  for (const entry of readdirSync(dir)) {
    const full = join(dir, entry);
    if (statSync(full).isDirectory()) {
      collectTsFiles(full, out);
    } else if (full.endsWith('.ts') || full.endsWith('.tsx')) {
      out.push(full);
    }
  }
  return out;
}

function scanProviderTokens(rel: string, content: string): string[] {
  const lowered = content.toLowerCase();
  const hits: string[] = [];
  for (const token of FORBIDDEN_PROVIDER_SUBSTRINGS) {
    if (lowered.includes(token)) {
      hits.push(`${rel}: forbidden provider substring '${token}'`);
    }
  }
  return hits;
}

describe('reconciler core purity', () => {
  it('contains zero provider or legacy media-center tokens in src/', () => {
    const srcDir = resolve(fileURLToPath(new URL('../src', import.meta.url)));
    const files = collectTsFiles(srcDir);
    expect(files.length).toBeGreaterThan(0);

    const violations: string[] = [];
    for (const file of files) {
      const rel = relative(srcDir, file).replace(/\\/g, '/');
      violations.push(...scanProviderTokens(rel, readFileSync(file, 'utf8')));
    }
    expect(violations).toEqual([]);
  });

  it('canary detects injected provider tokens', () => {
    const hits = scanProviderTokens('fake.ts', 'const app = "sweettv"; const y = "youtube";');
    expect(hits.some((h) => h.includes('sweettv'))).toBe(true);
    expect(hits.some((h) => h.includes('youtube'))).toBe(true);
    expect(scanProviderTokens('clean.ts', 'export const View = "View";')).toEqual([]);
  });
});
