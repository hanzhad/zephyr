import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const PKG_ROOT = path.resolve(__dirname, "..");
const SRC_DIR = path.join(PKG_ROOT, "src");
const INDEX_PATH = path.join(SRC_DIR, "index.ts");

const REQUIRED_PORT_INTERFACES = [
  "KernelClientPort",
  "ClockPort",
  "FocusBackendPort",
];

const REQUIRED_CONTRACT_TYPES = [
  "ClientCommand",
  "CoreEvent",
  "PlaybackSnapshot",
  "AudioSnapshot",
];

function stripComments(source) {
  return source
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .replace(/\/\/[^\n]*/g, "");
}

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

function extractInterfaceBody(source, name) {
  const declRe = new RegExp(
    `export\\s+interface\\s+${name}\\b[^{]*\\{`,
  );
  const match = declRe.exec(source);
  if (!match) return null;

  let depth = 1;
  let i = match.index + match[0].length;
  const start = i;
  while (i < source.length && depth > 0) {
    const ch = source[i];
    if (ch === "{") depth++;
    else if (ch === "}") depth--;
    i++;
  }
  if (depth !== 0) return null;
  return source.slice(start, i - 1).trim();
}

function extractContractsImports(source) {
  const importRe =
    /import\s+(?:type\s+)?\{([^}]*)\}\s+from\s+["']([^"']*contracts-ts[^"']*)["']/g;
  const imports = [];
  let match;
  while ((match = importRe.exec(source)) !== null) {
    const specifiers = match[1]
      .split(",")
      .map((s) => s.trim().replace(/^type\s+/, ""))
      .filter(Boolean)
      .map((s) => s.split(/\s+as\s+/)[0].trim());
    imports.push({
      from: match[2],
      specifiers,
      raw: match[0],
    });
  }
  return imports;
}

test("ui-ports src/index.ts exports required TypeScript port interfaces with non-empty bodies", () => {
  assert.ok(
    fs.existsSync(INDEX_PATH),
    `Expected TypeScript entry file at ${INDEX_PATH}`,
  );
  const source = stripComments(fs.readFileSync(INDEX_PATH, "utf8"));

  for (const iface of REQUIRED_PORT_INTERFACES) {
    const body = extractInterfaceBody(source, iface);
    assert.notEqual(
      body,
      null,
      `Expected exported TypeScript interface "${iface}" in v2/ui/packages/ui-ports/src/index.ts`,
    );
    assert.ok(
      body.length > 0 && /[A-Za-z_][A-Za-z0-9_]*\s*[?(:]/.test(body),
      `Expected exported interface "${iface}" to declare at least one member`,
    );
  }
});

test("ui-ports src/index.ts imports and references required contracts-ts types", () => {
  assert.ok(
    fs.existsSync(INDEX_PATH),
    `Expected TypeScript entry file at ${INDEX_PATH}`,
  );
  const source = stripComments(fs.readFileSync(INDEX_PATH, "utf8"));

  const imports = extractContractsImports(source);
  assert.ok(
    imports.length > 0,
    'Expected v2/ui/packages/ui-ports/src/index.ts to import types from "contracts-ts"',
  );

  const importedNames = new Set(imports.flatMap((imp) => imp.specifiers));
  let bodyWithoutImports = source;
  for (const imp of imports) {
    bodyWithoutImports = bodyWithoutImports.replace(imp.raw, "");
  }

  for (const typeName of REQUIRED_CONTRACT_TYPES) {
    assert.ok(
      importedNames.has(typeName),
      `Expected "${typeName}" to be imported from contracts-ts in src/index.ts`,
    );
    assert.match(
      bodyWithoutImports,
      new RegExp(`\\b${typeName}\\b`),
      `Expected "${typeName}" to be referenced in ui-ports definitions (not just imported)`,
    );
  }
});

test("ui-ports contains zero legacy prefix and zero backdrop-filter or blur(", () => {
  const scanTargets = [
    path.join(PKG_ROOT, "package.json"),
    ...listFilesRecursive(SRC_DIR),
  ].filter((f) => fs.existsSync(f));

  assert.ok(scanTargets.length > 0, "Expected files to scan in ui-ports");

  const forbiddenPrefix = "zeph" + "yr-";
  const forbiddenBackdrop = "backdrop" + "-filter";
  const forbiddenBlurRe = new RegExp("bl" + "ur\\s*\\(", "i");

  for (const file of scanTargets) {
    const text = fs.readFileSync(file, "utf8");
    const rel = path.relative(PKG_ROOT, file);
    assert.ok(
      !text.includes(forbiddenPrefix),
      `Forbidden legacy prefix found in ${rel}`,
    );
    assert.ok(
      !text.toLowerCase().includes(forbiddenBackdrop),
      `Forbidden CSS property found in ${rel}`,
    );
    assert.ok(
      !forbiddenBlurRe.test(text),
      `Forbidden blur call found in ${rel}`,
    );
  }
});
