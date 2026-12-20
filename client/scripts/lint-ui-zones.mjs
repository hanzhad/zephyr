import { readdirSync, readFileSync, statSync } from 'node:fs';
import { dirname, extname, join, normalize, relative, resolve } from 'node:path';
import { performance } from 'node:perf_hooks';
import { fileURLToPath } from 'node:url';

const PROVIDER_PATTERNS = [
  { label: 'sweet', rx: /\bsweet(?:tv|_tv|-tv|\.tv)?\b/i },
  { label: 'youtube', rx: /\byoutube\b/i },
  { label: 'ytkeys', rx: /\bytkeys\b/i },
  { label: 'hdrezka', rx: /\bhdrezka\b/i },
  { label: 'kodi', rx: /\bkodi\b/i },
  { label: 'netflix', rx: /\bnetflix\b/i },
  { label: 'jellyfin', rx: /\bjellyfin\b/i },
  { label: 'plex', rx: /\bplex\b/i },
];

const DOM_PATTERNS = [
  { label: 'window global', rx: /(?<![.\w])window(?:\s*[.[;,)]|$)/ },
  { label: 'document global', rx: /(?<![.\w])document(?:\s*[.[;,)]|$)/ },
  { label: 'localStorage', rx: /\blocalStorage\b/ },
  { label: 'HTMLElement', rx: /\bHTMLElement\b/ },
  { label: 'flexWrap style', rx: /\bflexWrap\b/ },
];

const RAW_HTML_TAG_RX = /<(div|span|button|input|select|textarea|img|dialog|style)\b/;
const DINGBAT_RX = /[\u2190-\u2BFF★►▼●■▸⚙⌂◈▤◫◉◷↺≡▲▼⌕📺☆↵←✓]/;
const LEGACY_RAIL_RX = /\b(NavigationRail|RAIL_COLLAPSED_WIDTH|RAIL_EXPANDED_WIDTH|subtleBorder)\b/;
const PLACEHOLDER_SLOP_RX = /(['"`])(?:[^'"`]*\bDEMO\b[^'"`]*|[^'"`]*\/tmp\/[^\s'"`]*nonexistent[^'"`]*)\1/;
const COLOR_HEX_STRING_RX = /(['"`])#[0-9a-fA-F]{3,8}\1/;
const COLOR_HEX_INT_RX = /\b0x[0-9a-fA-F]{6,8}\b/;
const COLOR_FN_RX = /\b(?:rgba?|hsla?)\s*\(/i;
const ONE_PX_BORDER_RX = /\bborderWidth\s*:\s*1\b|\b1px\s+solid\b/i;

const IMPORT_RE =
  /\b(?:import|export)\s+(?:type\s+)?(?:[\s\S]*?\s+from\s+)?['"]([^'"]+)['"]/g;
const RECONCILER_RAW_IMPORT_RE =
  /\bimport\s+\{([^}]*)\}\s+from\s+['"]@tvos\/reconciler['"]/g;

function stripComments(source) {
  return source
    .replace(/\/\*[\s\S]*?\*\//g, (m) => m.replace(/[^\n]/g, ' '))
    .replace(/\/\/[^\n]*/g, (m) => ' '.repeat(m.length));
}

export function classifyZone(relPath) {
  const p = relPath.replace(/\\/g, '/');
  if (p.includes('/tests/') || /\.(test|spec)\.tsx?$/.test(p)) {
    return 'TEST';
  }
  if (p.includes('packages/ui-kit/src/testing/')) {
    return 'TEST_HARNESS';
  }
  if (p === 'packages/ui-kit/src/tokens.ts' || p.endsWith('/tokens.ts')) {
    return 'A0:tokens';
  }
  if (p.includes('packages/ui-kit/src/icons/')) {
    return 'A0:icons';
  }
  if (p.includes('packages/ui-kit/src/atoms/')) {
    return 'A0:atoms';
  }
  if (p.includes('packages/ui-kit/src/composites/')) {
    return 'A1:composites';
  }
  if (p.includes('packages/ui-kit/src/templates/')) {
    return 'A1:templates';
  }
  if (p === 'packages/ui-kit/src/index.ts') {
    return 'A1:entry';
  }
  if (p.includes('apps/tv-shell/src/') || p.includes('/screens/')) {
    return 'B:screen';
  }
  return 'OTHER';
}

function resolveRelativeTargetZone(fileRelPath, specifier) {
  if (!specifier.startsWith('.')) {
    return null;
  }
  const baseDir = dirname(fileRelPath.replace(/\\/g, '/'));
  const resolved = normalize(join(baseDir, specifier))
    .replace(/\\/g, '/')
    .replace(/\.js$/, '.ts');
  if (resolved.endsWith('/tokens.ts') || resolved === 'packages/ui-kit/src/tokens.ts') {
    return 'A0:tokens';
  }
  if (resolved.includes('packages/ui-kit/src/icons/') || resolved.endsWith('/icons')) {
    return 'A0:icons';
  }
  if (resolved.includes('packages/ui-kit/src/atoms/') || resolved.endsWith('/atoms')) {
    return 'A0:atoms';
  }
  if (
    resolved.includes('packages/ui-kit/src/composites/') ||
    resolved.endsWith('/composites')
  ) {
    return 'A1:composites';
  }
  if (
    resolved.includes('packages/ui-kit/src/templates/') ||
    resolved.endsWith('/templates')
  ) {
    return 'A1:templates';
  }
  if (resolved.includes('packages/ui-kit/src/testing/') || resolved.endsWith('/testing')) {
    return 'TEST_HARNESS';
  }
  return null;
}

const ALLOWED_LOCAL_TARGETS = {
  'A0:tokens': new Set([]),
  'A0:icons': new Set(['A0:tokens', 'A0:icons']),
  'A0:atoms': new Set(['A0:tokens', 'A0:icons', 'A0:atoms']),
  'A1:composites': new Set(['A0:tokens', 'A0:icons', 'A0:atoms', 'A1:composites']),
  'A1:templates': new Set([
    'A0:tokens',
    'A0:icons',
    'A0:atoms',
    'A1:composites',
    'A1:templates',
  ]),
  'A1:entry': new Set([
    'A0:tokens',
    'A0:icons',
    'A0:atoms',
    'A1:composites',
    'A1:templates',
  ]),
};

/**
 * Lints a single source string with an explicit virtual relative path (used by CLI & unit fixtures).
 */
export function lintSource(relPath, content) {
  const normRel = relPath.replace(/\\/g, '/');
  const zone = classifyZone(normRel);
  if (zone === 'TEST' || zone === 'OTHER') {
    return [];
  }

  const violations = [];
  const code = stripComments(content);
  const inUiKit = normRel.startsWith('packages/ui-kit/src/');
  const isZoneA0 = zone.startsWith('A0:');
  const isZoneA1 = zone.startsWith('A1:');
  const isZoneB = zone === 'B:screen';

  // 1. Provider purity & DOM bans inside packages/ui-kit/src/
  if (inUiKit) {
    for (const p of PROVIDER_PATTERNS) {
      if (p.rx.test(content)) {
        violations.push(`${normRel}: [kill-list/provider] forbidden provider reference '${p.label}'`);
      }
    }
    for (const d of DOM_PATTERNS) {
      if (d.rx.test(code)) {
        violations.push(`${normRel}: [kill-list/dom] forbidden ${d.label}`);
      }
    }
  }

  // 2. Global Kill-List checks across all UI zones (A0, A1, B)
  if (zone !== 'TEST_HARNESS') {
    const dingbatMatch = DINGBAT_RX.exec(code);
    if (dingbatMatch) {
      violations.push(
        `${normRel}: [kill-list/dingbat] forbidden Unicode dingbat '${dingbatMatch[0]}'`
      );
    }
    const legacyMatch = LEGACY_RAIL_RX.exec(code);
    if (legacyMatch) {
      violations.push(
        `${normRel}: [kill-list/legacy] retired symbol '${legacyMatch[0]}' is forbidden`
      );
    }
    if (PLACEHOLDER_SLOP_RX.test(code)) {
      violations.push(`${normRel}: [kill-list/slop] forbidden placeholder literal (DEMO / /tmp/*nonexistent*)`);
    }
    const htmlMatch = RAW_HTML_TAG_RX.exec(code);
    if (htmlMatch) {
      violations.push(`${normRel}: [zone/raw-html] forbidden HTML tag <${htmlMatch[1]}>`);
    }
  }

  // 3. Import DAG & raw reconciler checks
  if (zone !== 'TEST_HARNESS') {
    let match;
    IMPORT_RE.lastIndex = 0;
    while ((match = IMPORT_RE.exec(code)) !== null) {
      const spec = match[1];
      if (/\.(?:test|spec)(?:\.[jt]sx?)?$|\/__tests__\/|\/tests\/|\/testing(?:\/|$)/.test(spec)) {
        violations.push(`${normRel}: [dag/test-import] production zone cannot import test module '${spec}'`);
      }

      if (zone === 'A0:tokens' && (spec === '@tvos/reconciler' || spec === 'react-dom')) {
        violations.push(`${normRel}: [dag/a0-tokens] tokens.ts cannot import '${spec}'`);
      }

      if (isZoneB && /(?:^|\/)(?:theme|FocusFrame)(?:\.js|\.tsx?)?$/.test(spec)) {
        violations.push(`${normRel}: [kill-list/wrapper] Zone B cannot import local wrapper '${spec}'`);
      }

      const targetZone = resolveRelativeTargetZone(normRel, spec);
      if (targetZone && ALLOWED_LOCAL_TARGETS[zone]) {
        if (!ALLOWED_LOCAL_TARGETS[zone].has(targetZone)) {
          violations.push(
            `${normRel}: [dag/order] ${zone} cannot import ${targetZone} ('${spec}')`
          );
        }
      }
    }

    if (isZoneA1 || isZoneB) {
      RECONCILER_RAW_IMPORT_RE.lastIndex = 0;
      let recMatch;
      while ((recMatch = RECONCILER_RAW_IMPORT_RE.exec(code)) !== null) {
        const importedNames = recMatch[1]
          .split(',')
          .map((s) => s.trim().split(/\s+as\s+/)[0])
          .filter(Boolean);
        for (const name of importedNames) {
          if (name === 'View' || name === 'Text' || name === 'Image') {
            violations.push(
              `${normRel}: [zone/raw-reconciler] ${zone} cannot import raw '${name}' from '@tvos/reconciler' (Zone A0 only)`
            );
          }
        }
      }
    }
  }

  // 4. Token & Surface Lock outside Zone A0 (A1 and B)
  if ((isZoneA1 || isZoneB) && zone !== 'A1:entry') {
    if (COLOR_HEX_STRING_RX.test(code)) {
      violations.push(
        `${normRel}: [token/hex] hardcoded #hex color literal outside Zone A0`
      );
    }
    if (COLOR_HEX_INT_RX.test(code)) {
      violations.push(
        `${normRel}: [token/rgba-int] hardcoded 0xRRGGBBAA color literal outside Zone A0`
      );
    }
    if (COLOR_FN_RX.test(code)) {
      violations.push(
        `${normRel}: [token/color-fn] hardcoded rgb()/rgba()/hsl() literal outside Zone A0`
      );
    }
    if (ONE_PX_BORDER_RX.test(code)) {
      violations.push(
        `${normRel}: [surface/splitter] forbidden 1px border splitter outside Zone A0`
      );
    }
  }

  return violations;
}

function collectFiles(dir, out = []) {
  for (const entry of readdirSync(dir)) {
    if (entry === 'node_modules' || entry === 'dist' || entry === '.git') continue;
    const full = join(dir, entry);
    const st = statSync(full);
    if (st.isDirectory()) {
      collectFiles(full, out);
    } else {
      const ext = extname(full);
      if (ext === '.ts' || ext === '.tsx') {
        out.push(full);
      }
    }
  }
  return out;
}

export function lintUiPaths(clientRoot, targets = ['packages/ui-kit']) {
  const t0 = performance.now();
  const files = [];
  for (const target of targets) {
    const absTarget = resolve(clientRoot, target);
    const st = statSync(absTarget);
    if (st.isDirectory()) {
      collectFiles(absTarget, files);
    } else {
      files.push(absTarget);
    }
  }

  const violations = [];
  for (const file of files) {
    const rel = relative(clientRoot, file).replace(/\\/g, '/');
    const content = readFileSync(file, 'utf8');
    violations.push(...lintSource(rel, content));
  }

  const elapsedMs = Number((performance.now() - t0).toFixed(2));
  return {
    filesScanned: files.length,
    violations,
    elapsedMs,
  };
}

// CLI entry point
const isMain =
  process.argv[1] &&
  resolve(fileURLToPath(import.meta.url)) === resolve(process.argv[1]);

if (isMain) {
  const scriptDir = dirname(fileURLToPath(import.meta.url));
  const clientRoot = resolve(scriptDir, '..');
  const args = process.argv.slice(2);
  const targets = args.length > 0 ? args : ['packages/ui-kit'];

  const result = lintUiPaths(clientRoot, targets);
  if (result.violations.length > 0) {
    console.error(
      `lint:ui FAILED (${result.violations.length} violation(s) across ${result.filesScanned} files in ${result.elapsedMs}ms):`
    );
    for (const v of result.violations) {
      console.error(`  - ${v}`);
    }
    process.exit(1);
  }
  console.log(
    `lint:ui PASSED (${result.filesScanned} files scanned in ${result.elapsedMs}ms, 0 violations)`
  );
}
