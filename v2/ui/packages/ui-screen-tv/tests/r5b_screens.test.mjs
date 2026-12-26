/**
 * Failing acceptance tests for Wave 2 slice R5b (`v2/ui/packages/ui-screen-tv`).
 *
 * Expected exports added in `../src/index.ts`:
 * - `createChannelsScreen(input)` -> `{ kind: "screen", screen: "Channels", ... }`
 * - `createMoviesScreen(input)` -> `{ kind: "screen", screen: "Movies", ... }`
 * - `createDetailScreen(input)` -> `{ kind: "screen", screen: "Detail", ... }`
 * - `createPlayerOsdScreen(input)` -> `{ kind: "screen", screen: "PlayerOsd", hasCornerClock: false, ... }`
 * - `renderScreenToHostElement(screen, viewport, options?)`
 *     where `options?.readAssetPixel?: (id, variant) => { width, height, pixels } | null`
 *     emits `textured-quad` nodes for `GlyphAtlas` (Alpha8) and available `Asset` posters (Rgba8),
 *     and emits a dark placeholder `rect` on `null` cache miss.
 * - `submitFrameWithContextReset({ screen, viewport, fontAtlasPages, readAssetPixel, uploadTexture, submitUiFrame })`
 *     re-uploads `Alpha8` glyph atlas pages and `Rgba8` posters at `new_epoch` on `ContextReset`
 *     and resubmits the recovered `UiFrame`.
 */

import test from "node:test";
import assert from "node:assert/strict";

import { createFocusState } from "../../ui-focus/src/index.ts";
import { createHostRoot } from "../../ui-react-host/src/index.ts";
import { TYPOGRAPHY } from "../../ui-tokens/src/index.ts";
import {
  selectAudioViewModel,
  selectPlayerViewModel,
} from "../../ui-viewmodels/src/index.ts";
import {
  createHomeScreen,
  createChannelsScreen,
  createMoviesScreen,
  createDetailScreen,
  createSettingsScreen,
  createPlayerOsdScreen,
  renderScreenToHostElement,
  submitFrameWithContextReset,
} from "../src/index.ts";

const VIEWPORT = { width: 1920, height: 1080, surface_epoch: 1 };

const SAMPLE_MEDIA = [
  { id: "ch1", kind: "Channel", title: "News One", category: "News", duration_sec: 0 },
  { id: "mv1", kind: "Movie", title: "Alpine Drift", category: "Drama", duration_sec: 5400 },
  { id: "mv2", kind: "Movie", title: "Solar Harbor", category: "Sci-Fi", duration_sec: 6120 },
];

const SETTINGS_SECTIONS = [
  { id: "display", label: "Display", items: ["resolution", "overscan"] },
  { id: "audio", label: "Audio", items: ["output", "volume"] },
];

const FORBIDDEN_PATTERNS = [
  { label: "CSS backdrop filter", re: new RegExp("backdrop-" + "filter", "i") },
  { label: "JS backdrop filter", re: new RegExp("backdrop" + "Filter", "i") },
  { label: "blur function call", re: new RegExp("\\bbl" + "ur\\s*\\(", "i") },
];

function assertNoForbiddenStyles(value, context) {
  const text = typeof value === "string" ? value : JSON.stringify(value);
  for (const { label, re } of FORBIDDEN_PATTERNS) {
    assert.ok(!re.test(text), `Forbidden ${label} found in ${context}`);
  }
}

function assertBalancedClips(ops) {
  let depth = 0;
  for (let i = 0; i < ops.length; i++) {
    const op = ops[i];
    if (op && typeof op === "object" && "PushClip" in op) {
      depth += 1;
    } else if (op === "PopClip") {
      depth -= 1;
      assert.ok(depth >= 0, `unbalanced PopClip at op index ${i}`);
    }
  }
  assert.equal(depth, 0, `unclosed PushClip op(s): depth=${depth}`);
}

function topLevelClips(ops) {
  let depth = 0;
  const clips = [];
  for (const op of ops) {
    if (op && typeof op === "object" && "PushClip" in op) {
      if (depth === 0) clips.push(op.PushClip.rect);
      depth += 1;
    } else if (op === "PopClip") {
      depth = Math.max(0, depth - 1);
    }
  }
  return clips;
}

function rectsOverlap(a, b) {
  return (
    a.x < b.x + b.width &&
    b.x < a.x + a.width &&
    a.y < b.y + b.height &&
    b.y < a.y + a.height
  );
}

function buildAllSixScreens() {
  const focus = createFocusState({
    routeStack: [{ screen: "Home" }],
    activePane: "rail",
    railIndex: 0,
    detailIndex: 0,
    sections: SETTINGS_SECTIONS.map((s) => ({ id: s.id, items: s.items })),
  });
  const player = selectPlayerViewModel({
    phase: "Playing",
    position_sec: 120,
    duration_sec: 3600,
    title: "Alpine Drift",
  });
  const audio = selectAudioViewModel({ volume: 70, muted: false });

  return [
    createHomeScreen({ items: SAMPLE_MEDIA, focus }),
    createChannelsScreen({ items: SAMPLE_MEDIA, focus }),
    createMoviesScreen({ items: SAMPLE_MEDIA, focus }),
    createDetailScreen({ item: SAMPLE_MEDIA[1], focus }),
    createSettingsScreen({ sections: SETTINGS_SECTIONS, focus }),
    createPlayerOsdScreen({ player, audio, focus }),
  ];
}

test("all 6 canonical screens render balanced contract frames with DejaVuSans typography", () => {
  assert.equal(TYPOGRAPHY.fontFamily, "DejaVuSans");
  const screens = buildAllSixScreens();
  const names = screens.map((s) => s.screen);
  assert.deepEqual(names, ["Home", "Channels", "Movies", "Detail", "Settings", "PlayerOsd"]);

  const host = createHostRoot(VIEWPORT);
  for (const screen of screens) {
    assertNoForbiddenStyles(screen, screen.screen);
    const tree = renderScreenToHostElement(screen, VIEWPORT, {
      readAssetPixel: () => ({ width: 4, height: 4, pixels: new Uint8Array(64) }),
    });
    assertNoForbiddenStyles(tree, `${screen.screen} tree`);
    const frame = host.mount(tree);
    assertBalancedClips(frame.ops);
    assert.ok(frame.ops.length > 0, `${screen.screen} must emit draw ops`);
  }
});

test("Settings renders strictly 2 non-overlapping top-level PushClip panes (~33% / ~67%)", () => {
  const focus = createFocusState({
    routeStack: [{ screen: "Settings" }],
    activePane: "rail",
    railIndex: 0,
    detailIndex: 0,
    sections: SETTINGS_SECTIONS.map((s) => ({ id: s.id, items: s.items })),
  });
  const screen = createSettingsScreen({ sections: SETTINGS_SECTIONS, focus });
  const host = createHostRoot(VIEWPORT);
  const frame = host.mount(renderScreenToHostElement(screen, VIEWPORT));

  assertBalancedClips(frame.ops);
  const panes = topLevelClips(frame.ops);
  assert.equal(
    panes.length,
    2,
    `Settings must expose strictly 2 top-level PushClip panes, got ${panes.length}`,
  );
  const [left, right] = panes;
  assert.ok(!rectsOverlap(left, right), "Settings panes must not overlap");
  assert.ok(left.x < right.x, "left Categories rail must precede right Options detail");

  const leftPct = (left.width / VIEWPORT.width) * 100;
  const rightPct = (right.width / VIEWPORT.width) * 100;
  assert.ok(leftPct >= 30 && leftPct <= 36, `left rail width must be ~33%, got ${leftPct.toFixed(1)}%`);
  assert.ok(rightPct >= 64 && rightPct <= 70, `right detail width must be ~67%, got ${rightPct.toFixed(1)}%`);
});

test("PlayerOsd has hasCornerClock=false and zero glyph ops in top-right quadrant", () => {
  const focus = createFocusState({ routeStack: [{ screen: "PlayerOsd" }] });
  const player = selectPlayerViewModel({
    phase: "Playing",
    position_sec: 45,
    duration_sec: 600,
    title: "News One",
  });
  const audio = selectAudioViewModel({ volume: 80, muted: false });
  const screen = createPlayerOsdScreen({ player, audio, focus });

  assert.equal(screen.screen, "PlayerOsd");
  assert.equal(screen.hasCornerClock, false);

  const host = createHostRoot(VIEWPORT);
  const frame = host.mount(renderScreenToHostElement(screen, VIEWPORT));
  assertBalancedClips(frame.ops);

  const cornerX = Math.floor((3 * VIEWPORT.width) / 4);
  const cornerYLimit = Math.floor(VIEWPORT.height / 8);
  const glyphOps = frame.ops.filter(
    (op) => op && typeof op === "object" && "TexturedQuad" in op && "GlyphAtlas" in op.TexturedQuad.key,
  );
  assert.ok(glyphOps.length > 0, "PlayerOsd must emit GlyphAtlas TexturedQuad ops");

  for (const op of glyphOps) {
    const { dst } = op.TexturedQuad;
    assert.ok(
      !(dst.x >= cornerX && dst.y < cornerYLimit),
      `PlayerOsd must not emit glyph in top-right clock zone: ${JSON.stringify(dst)}`,
    );
  }
});

test("renderScreenToHostElement emits GlyphAtlas quads, Rgba8 poster blits, and dark placeholders on miss", () => {
  const focus = createFocusState({ routeStack: [{ screen: "Movies" }] });
  const screen = createMoviesScreen({ items: SAMPLE_MEDIA, focus });
  const host = createHostRoot(VIEWPORT);

  const hitCalls = [];
  const hitFrame = host.mount(
    renderScreenToHostElement(screen, VIEWPORT, {
      readAssetPixel: (id, variant) => {
        hitCalls.push({ id, variant });
        return { width: 4, height: 4, pixels: new Uint8Array(64) };
      },
    }),
  );
  assert.ok(hitCalls.length > 0, "must query non-blocking readAssetPixel for movie posters");
  assert.ok(
    hitFrame.ops.some((op) => op?.TexturedQuad?.key && "GlyphAtlas" in op.TexturedQuad.key),
    "must emit GlyphAtlas TexturedQuad ops",
  );
  assert.ok(
    hitFrame.ops.some((op) => op?.TexturedQuad?.key && "Asset" in op.TexturedQuad.key),
    "must emit Asset TexturedQuad poster blits on pixel hit",
  );

  const missFrame = host.mount(
    renderScreenToHostElement(screen, VIEWPORT, {
      readAssetPixel: () => null,
    }),
  );
  assert.ok(
    !missFrame.ops.some((op) => op?.TexturedQuad?.key && "Asset" in op.TexturedQuad.key),
    "must not emit dangling Asset TexturedQuad on null pixel miss",
  );
  assert.ok(
    missFrame.ops.some(
      (op) =>
        op?.Rect &&
        op.Rect.dst.width >= 40 &&
        op.Rect.dst.height >= 40 &&
        op.Rect.color.r < 64 &&
        op.Rect.color.g < 64 &&
        op.Rect.color.b < 64 &&
        op.Rect.color.a === 255,
    ),
    "must emit a dark placeholder Rect on null pixel miss",
  );
});

test("submitFrameWithContextReset re-uploads Alpha8 atlas and Rgba8 posters at new epoch", () => {
  const focus = createFocusState({ routeStack: [{ screen: "Home" }] });
  const screen = createHomeScreen({ items: SAMPLE_MEDIA, focus });
  const fontAtlasPages = [
    { index: 0, width: 512, height: 512, pixels: new Uint8Array(512 * 512) },
  ];

  const uploads = [];
  const submitted = [];
  let triggerReset = true;

  const result = submitFrameWithContextReset({
    screen,
    viewport: { width: 1920, height: 1080, surface_epoch: 10 },
    fontAtlasPages,
    readAssetPixel: () => ({ width: 4, height: 4, pixels: new Uint8Array(64) }),
    uploadTexture: (epoch, key, width, height, format, bytes) => {
      uploads.push({ epoch, key, width, height, format, len: bytes.byteLength });
      return { ok: true };
    },
    submitUiFrame: (frame) => {
      if (triggerReset) {
        triggerReset = false;
        return { ok: false, error: { ContextReset: { new_epoch: 11 } } };
      }
      submitted.push(frame);
      return { ok: true };
    },
  });

  assert.equal(result.surface_epoch, 11);
  assert.ok(
    uploads.some((u) => u.epoch === 11 && u.format === "Alpha8"),
    "ContextReset must trigger Alpha8 glyph atlas re-upload at epoch 11",
  );
  assert.ok(
    uploads.some((u) => u.epoch === 11 && u.format === "Rgba8"),
    "ContextReset must trigger Rgba8 poster re-upload at epoch 11",
  );
  assert.equal(submitted.length, 1);
  assert.equal(submitted[0].surface_epoch, 11);
});