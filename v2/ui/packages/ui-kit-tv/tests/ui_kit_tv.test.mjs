import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

import {
  COLORS,
  ELEVATION,
  RADII,
  SPACING,
  TYPOGRAPHY,
} from "../../ui-tokens/src/index.ts";
import { createFocusState, handleKey } from "../../ui-focus/src/index.ts";
import {
  createButtonSpec,
  createCardSpec,
  createFocusRingSpec,
  createModalSpec,
  createRailSpec,
  resolvePaneFocus,
} from "../src/index.ts";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const PKG_ROOT = path.resolve(__dirname, "..");
const SRC_DIR = path.join(PKG_ROOT, "src");

const FORBIDDEN_PATTERNS = [
  { label: "legacy prefix", re: new RegExp("zep" + "hyr-") },
  { label: "CSS backdrop filter", re: new RegExp("backdrop-" + "filter", "i") },
  { label: "JS backdrop filter", re: new RegExp("backdrop" + "Filter", "i") },
  {
    label: "CSS filter blur",
    re: new RegExp("filter\\s*:\\s*[^;\\n]*" + "blur", "i"),
  },
  { label: "blur function call", re: new RegExp("\\bbl" + "ur\\s*\\(", "i") },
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

function assertNoForbiddenPatterns(text, context) {
  for (const { label, re } of FORBIDDEN_PATTERNS) {
    assert.ok(!re.test(text), `Forbidden ${label} found in ${context}`);
  }
}

test("createButtonSpec returns token-backed button descriptor with focused elevation", () => {
  const unfocused = createButtonSpec({
    id: "btn-play",
    label: "Play",
    variant: "primary",
    focused: false,
  });

  assert.equal(unfocused.kind, "button");
  assert.equal(unfocused.id, "btn-play");
  assert.equal(unfocused.label, "Play");
  assert.equal(unfocused.focused, false);
  assert.equal(unfocused.disabled, false);
  assert.equal(unfocused.variant, "primary");
  assert.equal(unfocused.style.backgroundColor, COLORS.accent);
  assert.equal(unfocused.style.color, COLORS.textPrimary);
  assert.equal(unfocused.style.fontFamily, TYPOGRAPHY.fontFamily);
  assert.equal(unfocused.style.fontSize, TYPOGRAPHY.sizes.label);
  assert.equal(unfocused.style.borderRadius, RADII.sm);
  assert.equal(unfocused.style.paddingX, SPACING.lg);
  assert.equal(unfocused.style.paddingY, SPACING.sm);
  assert.deepEqual(unfocused.style.elevation, ELEVATION.none);

  const focused = createButtonSpec({
    id: "btn-play",
    label: "Play",
    variant: "primary",
    focused: true,
  });

  assert.equal(focused.focused, true);
  assert.equal(focused.style.borderColor, COLORS.focusRing);
  assert.deepEqual(focused.style.elevation, ELEVATION.focused);

  assertNoForbiddenPatterns(JSON.stringify(unfocused), "button spec (unfocused)");
  assertNoForbiddenPatterns(JSON.stringify(focused), "button spec (focused)");
});

test("createCardSpec returns token-backed card descriptor and switches elevation on focus", () => {
  const base = createCardSpec({
    id: "card-1",
    title: "Movie Title",
    subtitle: "2026 · Drama",
    focused: false,
  });

  assert.equal(base.kind, "card");
  assert.equal(base.id, "card-1");
  assert.equal(base.title, "Movie Title");
  assert.equal(base.subtitle, "2026 · Drama");
  assert.equal(base.focused, false);
  assert.equal(base.style.backgroundColor, COLORS.surface);
  assert.equal(base.style.titleColor, COLORS.textPrimary);
  assert.equal(base.style.subtitleColor, COLORS.textSecondary);
  assert.equal(base.style.fontFamily, TYPOGRAPHY.fontFamily);
  assert.equal(base.style.borderRadius, RADII.md);
  assert.equal(base.style.padding, SPACING.md);
  assert.deepEqual(base.style.elevation, ELEVATION.card);

  const focused = createCardSpec({
    id: "card-1",
    title: "Movie Title",
    subtitle: "2026 · Drama",
    focused: true,
  });

  assert.equal(focused.focused, true);
  assert.equal(focused.style.backgroundColor, COLORS.surfaceRaised);
  assert.equal(focused.style.borderColor, COLORS.focusRing);
  assert.deepEqual(focused.style.elevation, ELEVATION.focused);

  assertNoForbiddenPatterns(JSON.stringify(base), "card spec (unfocused)");
  assertNoForbiddenPatterns(JSON.stringify(focused), "card spec (focused)");
});

test("createRailSpec builds rail descriptor with token spacing and active-pane item focus", () => {
  const inputItems = [
    { id: "c1", title: "One" },
    { id: "c2", title: "Two" },
    { id: "c3", title: "Three" },
  ];
  const inputSnapshot = structuredClone(inputItems);

  const rail = createRailSpec({
    id: "rail-featured",
    title: "Featured",
    items: inputItems,
    focusedIndex: 1,
    active: true,
  });

  assert.deepEqual(inputItems, inputSnapshot, "createRailSpec must not mutate items");
  assert.equal(rail.kind, "rail");
  assert.equal(rail.id, "rail-featured");
  assert.equal(rail.title, "Featured");
  assert.equal(rail.active, true);
  assert.equal(rail.focusedIndex, 1);
  assert.equal(rail.items.length, 3);
  assert.equal(rail.items[0].focused, false);
  assert.equal(rail.items[1].focused, true);
  assert.equal(rail.items[2].focused, false);
  assert.equal(rail.style.gap, SPACING.md);
  assert.equal(rail.style.paddingX, SPACING.safeX);
  assert.equal(rail.style.titleColor, COLORS.textPrimary);
  assert.equal(rail.style.fontFamily, TYPOGRAPHY.fontFamily);

  const inactiveRail = createRailSpec({
    id: "rail-featured",
    title: "Featured",
    items: inputItems,
    focusedIndex: 1,
    active: false,
  });

  assert.equal(inactiveRail.active, false);
  assert.ok(
    inactiveRail.items.every((item) => item.focused === false),
    "inactive rail must not mark any item focused",
  );

  assertNoForbiddenPatterns(JSON.stringify(rail), "rail spec (active)");
  assertNoForbiddenPatterns(JSON.stringify(inactiveRail), "rail spec (inactive)");
});

test("createModalSpec uses scrim, overlay elevation, and zero blur styles", () => {
  const modal = createModalSpec({
    id: "modal-confirm",
    title: "Confirm Exit",
    body: "Stop playback and leave?",
    open: true,
    actions: [
      { id: "act-cancel", label: "Cancel", focused: true },
      { id: "act-exit", label: "Exit", variant: "danger", focused: false },
    ],
  });

  assert.equal(modal.kind, "modal");
  assert.equal(modal.id, "modal-confirm");
  assert.equal(modal.title, "Confirm Exit");
  assert.equal(modal.body, "Stop playback and leave?");
  assert.equal(modal.open, true);
  assert.equal(modal.actions.length, 2);
  assert.equal(modal.actions[0].kind, "button");
  assert.equal(modal.actions[0].focused, true);
  assert.equal(modal.actions[1].kind, "button");
  assert.equal(modal.style.scrimColor, COLORS.scrim);
  assert.equal(modal.style.backgroundColor, COLORS.surfaceRaised);
  assert.equal(modal.style.borderColor, COLORS.border);
  assert.equal(modal.style.borderRadius, RADII.lg);
  assert.equal(modal.style.padding, SPACING.xl);
  assert.deepEqual(modal.style.elevation, ELEVATION.overlay);

  assertNoForbiddenPatterns(JSON.stringify(modal), "modal spec");
});

test("createFocusRingSpec uses COLORS.focusRing and ELEVATION.focused without blur", () => {
  const ring = createFocusRingSpec({
    visible: true,
    radius: RADII.md,
    width: 3,
  });

  assert.equal(ring.kind, "focus-ring");
  assert.equal(ring.visible, true);
  assert.equal(ring.color, COLORS.focusRing);
  assert.equal(ring.radius, RADII.md);
  assert.equal(ring.width, 3);
  assert.deepEqual(ring.elevation, ELEVATION.focused);

  const hidden = createFocusRingSpec({ visible: false });
  assert.equal(hidden.visible, false);

  assertNoForbiddenPatterns(JSON.stringify(ring), "focus-ring spec (visible)");
  assertNoForbiddenPatterns(JSON.stringify(hidden), "focus-ring spec (hidden)");
});

test("resolvePaneFocus integrates ui-focus navigation state with TV kit builders", () => {
  let state = createFocusState({
    routeStack: [{ screen: "Home" }, { screen: "Settings" }],
    activePane: "rail",
    railIndex: 0,
    detailIndex: 0,
    sections: [
      { id: "audio", items: ["output", "volume"] },
      { id: "display", items: ["resolution", "overscan"] },
    ],
  });

  assert.equal(resolvePaneFocus(state, "rail", 0), true);
  assert.equal(resolvePaneFocus(state, "rail", 1), false);
  assert.equal(resolvePaneFocus(state, "detail", 0), false);

  ({ state } = handleKey(state, "Down"));
  assert.equal(resolvePaneFocus(state, "rail", 0), false);
  assert.equal(resolvePaneFocus(state, "rail", 1), true);

  ({ state } = handleKey(state, "Right"));
  assert.equal(resolvePaneFocus(state, "rail", 1), false);
  assert.equal(resolvePaneFocus(state, "detail", 0), true);

  const ring = createFocusRingSpec({
    visible: resolvePaneFocus(state, "detail", 0),
  });
  assert.equal(ring.visible, true);
  assert.equal(ring.color, COLORS.focusRing);

  const card = createCardSpec({
    id: "detail-resolution",
    title: "Resolution",
    subtitle: "1080p",
    focused: resolvePaneFocus(state, "detail", 0),
  });
  assert.equal(card.focused, true);
  assert.deepEqual(card.style.elevation, ELEVATION.focused);
});

test("ui-kit-tv src and package.json contain zero forbidden blur patterns and zero legacy prefix", () => {
  const targets = [
    path.join(PKG_ROOT, "package.json"),
    ...listFilesRecursive(SRC_DIR),
  ].filter((f) => fs.existsSync(f));

  assert.ok(targets.length > 0, "Expected files to scan in ui-kit-tv");

  for (const file of targets) {
    const text = fs.readFileSync(file, "utf8");
    const rel = path.relative(PKG_ROOT, file);
    assertNoForbiddenPatterns(text, rel);
  }
});
