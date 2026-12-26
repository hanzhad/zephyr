import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { COLORS, TYPOGRAPHY, SPACING, RADII, ELEVATION } from "../src/index.ts";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const PKG_ROOT = path.resolve(__dirname, "..");
const SRC_DIR = path.join(PKG_ROOT, "src");

function assertNoForbiddenTokens(text, label) {
  const forbidden = [
    { name: "legacy prefix", re: new RegExp("zep" + "hyr-") },
    { name: "CSS backdrop filter", re: new RegExp("backdrop-" + "filter", "i") },
    { name: "JS backdrop filter", re: new RegExp("backdrop" + "Filter", "i") },
    { name: "filter blur call", re: new RegExp("\\bbl" + "ur\\s*\\(", "i") },
    { name: "blur token key", re: new RegExp("\\b" + "blur\\w*\\s*[:=]", "i") },
  ];
  for (const { name, re } of forbidden) {
    assert.ok(!re.test(text), `Forbidden ${name} found in ${label}`);
  }
}

test("COLORS defines canonical dark palette (#0B0F17 canvas, #151C28 card, #38BDF8 focus ring)", () => {
  assert.equal(COLORS.background.toUpperCase(), "#0B0F17");
  assert.equal(COLORS.surface.toUpperCase(), "#151C28");
  assert.equal(COLORS.focusRing.toUpperCase(), "#38BDF8");
});

test("ELEVATION.focused borderColor matches canonical focus ring #38BDF8", () => {
  assert.equal(ELEVATION.focused.borderColor.toUpperCase(), "#38BDF8");
});

test("exported token objects contain zero blur tokens or keys", () => {
  const serialized = JSON.stringify({
    COLORS,
    TYPOGRAPHY,
    SPACING,
    RADII,
    ELEVATION,
  });
  assertNoForbiddenTokens(serialized, "ui-tokens runtime exports");

  const srcText = fs.readFileSync(path.join(SRC_DIR, "index.ts"), "utf8");
  assertNoForbiddenTokens(srcText, "src/index.ts");
});
