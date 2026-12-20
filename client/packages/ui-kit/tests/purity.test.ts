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
  'plex',
];

const FORBIDDEN_DOM_PATTERNS: ReadonlyArray<{ label: string; rx: RegExp }> = [
  { label: 'window global', rx: /(?<![.\w])window(?:\s*[.[;,)]|$)/ },
  { label: 'document global', rx: /(?<![.\w])document(?:\s*[.[;,)]|$)/ },
  { label: 'localStorage', rx: /\blocalStorage\b/ },
  { label: 'HTMLElement', rx: /\bHTMLElement\b/ },
  { label: '<div> tag', rx: /<div\b/ },
  { label: '<span> tag', rx: /<span\b/ },
  { label: '<button> tag', rx: /<button\b/ },
  { label: '<img> tag', rx: /<img\b/ },
  { label: 'flexWrap style', rx: /\bflexWrap\b/ },
];

function collectSourceFiles(dir: string, out: string[] = []): string[] {
  for (const entry of readdirSync(dir)) {
    const full = join(dir, entry);
    if (statSync(full).isDirectory()) {
      collectSourceFiles(full, out);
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

function scanDomAndLayoutTokens(rel: string, content: string): string[] {
  const hits: string[] = [];
  for (const rule of FORBIDDEN_DOM_PATTERNS) {
    if (rule.rx.test(content)) {
      hits.push(`${rel}: forbidden ${rule.label}`);
    }
  }
  return hits;
}

describe('@tvos/ui-kit purity invariants', () => {
  it('contains zero provider or media-center tokens in packages/ui-kit/src/', () => {
    const srcDir = resolve(fileURLToPath(new URL('../src', import.meta.url)));
    const files = collectSourceFiles(srcDir);
    expect(files.length).toBeGreaterThan(0);

    const violations: string[] = [];
    for (const file of files) {
      const rel = relative(srcDir, file).replace(/\\/g, '/');
      violations.push(...scanProviderTokens(rel, readFileSync(file, 'utf8')));
    }
    expect(violations).toEqual([]);
  });

  it('contains zero DOM globals, HTML tags, or flexWrap in packages/ui-kit/src/', () => {
    const srcDir = resolve(fileURLToPath(new URL('../src', import.meta.url)));
    const files = collectSourceFiles(srcDir);
    expect(files.length).toBeGreaterThan(0);

    const violations: string[] = [];
    for (const file of files) {
      const rel = relative(srcDir, file).replace(/\\/g, '/');
      violations.push(...scanDomAndLayoutTokens(rel, readFileSync(file, 'utf8')));
    }
    expect(violations).toEqual([]);
  });

  it('keeps tokens.ts free of @tvos/reconciler and DOM imports', () => {
    const tokensPath = resolve(fileURLToPath(new URL('../src/tokens.ts', import.meta.url)));
    const content = readFileSync(tokensPath, 'utf8');
    expect(content).not.toContain('@tvos/reconciler');
    expect(content).not.toContain('react-dom');
    expect(scanDomAndLayoutTokens('tokens.ts', content)).toEqual([]);
  });

  it('contains zero Unicode dingbats or retired NavigationRail chrome in packages/ui-kit/src/', () => {
    const srcDir = resolve(fileURLToPath(new URL('../src', import.meta.url)));
    const files = collectSourceFiles(srcDir);
    const bannedGlyphs = /[\u2190-\u2BFF★►▼●■▸⚙⌂◈▤◫◉◷↺≡▲▼⌕📺☆↵←✓]/;
    const retiredChrome = /\b(NavigationRail|RAIL_COLLAPSED_WIDTH|RAIL_EXPANDED_WIDTH|subtleBorder)\b/;
    const violations: string[] = [];

    for (const file of files) {
      const rel = relative(srcDir, file).replace(/\\/g, '/');
      if (rel.startsWith('testing/')) continue;
      const content = readFileSync(file, 'utf8');
      const glyphMatch = bannedGlyphs.exec(content);
      if (glyphMatch) {
        violations.push(`${rel}: banned Unicode dingbat '${glyphMatch[0]}'`);
      }
      const railMatch = retiredChrome.exec(content);
      if (railMatch) {
        violations.push(`${rel}: retired chrome symbol '${railMatch[0]}'`);
      }
    }
    expect(violations).toEqual([]);
  });

  it('canary catches injected provider/DOM tokens and avoids bare max false positives', () => {
    const providerHits = scanProviderTokens(
      'fake.ts',
      'const a = "sweettv"; const b = "youtube"; const c = "netflix";'
    );
    expect(providerHits.some((h) => h.includes('sweettv'))).toBe(true);
    expect(providerHits.some((h) => h.includes('youtube'))).toBe(true);
    expect(providerHits.some((h) => h.includes('netflix'))).toBe(true);

    expect(
      scanProviderTokens('clean.ts', 'export const maxLines = 1; const maxVisible = 9;')
    ).toEqual([]);

    const domHits = scanDomAndLayoutTokens(
      'dom.tsx',
      'const el = document.createElement("div"); return <span>{window.innerWidth}</span>;'
    );
    expect(domHits.length).toBeGreaterThanOrEqual(3);
  });
});
