import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

import * as uiKit from "../src/index.ts";
import { COLORS, ELEVATION, TYPOGRAPHY } from "../../ui-tokens/src/index.ts";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const PKG_ROOT = path.resolve(__dirname, "..");
const SRC_DIR = path.join(PKG_ROOT, "src");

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

function assertNoForbiddenPatterns(text, label) {
  const forbidden = [
    { name: "legacy prefix", re: new RegExp("zep" + "hyr-") },
    { name: "CSS backdrop filter", re: new RegExp("backdrop-" + "filter", "i") },
    { name: "JS backdrop filter", re: new RegExp("backdrop" + "Filter", "i") },
    { name: "filter blur call", re: new RegExp("\\bbl" + "ur\\s*\\(", "i") },
    { name: "corner clock in player", re: /corner[-_]?clock|wall[-_]?clock|clockBadge/i },
  ];
  for (const { name, re } of forbidden) {
    assert.ok(!re.test(text), `Forbidden ${name} found in ${label}`);
  }
}

test("createPosterSpec exports token-backed poster descriptor with zero blur", () => {
  assert.equal(
    typeof uiKit.createPosterSpec,
    "function",
    "Expected ui-kit-tv to export createPosterSpec",
  );

  const poster = uiKit.createPosterSpec({
    id: "poster-1",
    title: "Solaris",
    imageUrl: "https://images.example/solaris.jpg",
    focused: true,
  });

  assert.equal(poster.kind, "poster");
  assert.equal(poster.id, "poster-1");
  assert.equal(poster.title, "Solaris");
  assert.equal(poster.imageUrl, "https://images.example/solaris.jpg");
  assert.equal(poster.focused, true);
  assert.equal(poster.style.borderColor, COLORS.focusRing);
  assert.equal(poster.style.fontFamily, TYPOGRAPHY.fontFamily);
  assert.deepEqual(poster.style.elevation, ELEVATION.focused);

  assertNoForbiddenPatterns(JSON.stringify(poster), "poster spec");
});

test("createTextSpec exports DejaVuSans text descriptor with zero blur", () => {
  assert.equal(
    typeof uiKit.createTextSpec,
    "function",
    "Expected ui-kit-tv to export createTextSpec",
  );

  const text = uiKit.createTextSpec({
    id: "title-1",
    text: "Now Playing",
    variant: "title",
  });

  assert.equal(text.kind, "text");
  assert.equal(text.id, "title-1");
  assert.equal(text.text, "Now Playing");
  assert.equal(text.variant, "title");
  assert.equal(text.style.fontFamily, TYPOGRAPHY.fontFamily);
  assert.equal(text.style.fontSize, TYPOGRAPHY.sizes.title);
  assert.equal(text.style.color, COLORS.textPrimary);

  assertNoForbiddenPatterns(JSON.stringify(text), "text spec");
});

test("ui-kit-tv src has zero blur and zero corner clock in player", () => {
  const files = listFilesRecursive(SRC_DIR);
  assert.ok(files.length > 0, "Expected source files in ui-kit-tv/src");
  for (const file of files) {
    const content = fs.readFileSync(file, "utf8");
    assertNoForbiddenPatterns(content, path.relative(PKG_ROOT, file));
  }
});
