import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const PKG_ROOT = path.resolve(__dirname, "..");
const SRC_DIR = path.join(PKG_ROOT, "src");
const ENTRY_FILE = path.join(SRC_DIR, "index.ts");

const REQUIRED_EXPORTS = [
  "COLORS",
  "TYPOGRAPHY",
  "SPACING",
  "RADII",
  "ELEVATION",
];

function listFilesRecursive(dir) {
  if (!fs.existsSync(dir)) return [];
  const out = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      out.push(...listFilesRecursive(full));
    } else if (entry.isFile()) {
      out.push(full);
    }
  }
  return out.sort();
}

function readEntry() {
  assert.ok(fs.existsSync(ENTRY_FILE), `Expected entry file at ${ENTRY_FILE}`);
  return fs.readFileSync(ENTRY_FILE, "utf8");
}

function extractExportedObjectBody(source, name) {
  const declRe = new RegExp(
    `export\\s+const\\s+${name}\\b(?:\\s*:\\s*[^=]+)?\\s*=\\s*\\{`,
  );
  const match = declRe.exec(source);
  if (!match) return null;

  const openIndex = match.index + match[0].length - 1;
  let depth = 0;
  for (let i = openIndex; i < source.length; i++) {
    const ch = source[i];
    if (ch === "{") depth++;
    else if (ch === "}") {
      depth--;
      if (depth === 0) {
        return source.slice(openIndex + 1, i);
      }
    }
  }
  return null;
}

test("ui-tokens/src/index.ts exports COLORS, TYPOGRAPHY, SPACING, RADII, and ELEVATION as non-empty objects", () => {
  const source = readEntry();

  for (const name of REQUIRED_EXPORTS) {
    const body = extractExportedObjectBody(source, name);
    assert.ok(
      body !== null,
      `Expected exported object constant "${name}" in src/index.ts`,
    );
    const trimmed = body
      .replace(/\/\*[\s\S]*?\*\//g, "")
      .replace(/\/\/.*$/gm, "")
      .trim();
    assert.ok(
      trimmed.length > 0 && trimmed.includes(":"),
      `Expected exported object "${name}" to contain at least one token entry`,
    );
  }
});

test("TYPOGRAPHY token group specifies DejaVuSans font family", () => {
  const source = readEntry();
  const body = extractExportedObjectBody(source, "TYPOGRAPHY");
  assert.ok(
    body !== null,
    'Expected exported object constant "TYPOGRAPHY" in src/index.ts',
  );
  assert.match(
    body,
    /DejaVuSans/,
    "Expected TYPOGRAPHY to reference DejaVuSans",
  );
});

test("ui-tokens contains zero forbidden blur tokens and zero legacy prefix", () => {
  const scanTargets = [
    path.join(PKG_ROOT, "package.json"),
    ...listFilesRecursive(SRC_DIR),
  ].filter((f) => fs.existsSync(f));

  assert.ok(scanTargets.length > 0, "Expected files to scan in ui-tokens");

  const forbiddenPatterns = [
    { label: "legacy prefix", re: new RegExp("zep" + "hyr-") },
    { label: "CSS backdrop filter", re: new RegExp("backdrop-" + "filter", "i") },
    { label: "JS backdrop filter", re: new RegExp("backdrop" + "Filter", "i") },
    { label: "CSS filter blur", re: new RegExp("filter\\s*:\\s*[^;\\n]*" + "blur", "i") },
    { label: "blur function call", re: new RegExp("\\bbl" + "ur\\s*\\(", "i") },
  ];

  for (const file of scanTargets) {
    const text = fs.readFileSync(file, "utf8");
    const rel = path.relative(PKG_ROOT, file);
    for (const { label, re } of forbiddenPatterns) {
      assert.ok(!re.test(text), `Forbidden ${label} found in ${rel}`);
    }
  }
});