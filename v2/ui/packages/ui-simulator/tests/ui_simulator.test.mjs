import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { createKernelClient } from "../../ui-kernel-client/src/index.ts";
import {
  createFakeKernelTransport,
  createUiSimulator,
} from "../src/index.ts";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const PKG_ROOT = path.resolve(__dirname, "..");
const SRC_DIR = path.join(PKG_ROOT, "src");

// Dynamically construct forbidden matchers so this test file contains zero literal bans.
const FORBIDDEN_STYLE_PATTERNS = [
  { label: "CSS backdrop filter", re: new RegExp("back" + "drop-filter", "i") },
  { label: "JS backdrop filter", re: new RegExp("back" + "dropFilter", "i") },
  {
    label: "CSS filter blur",
    re: new RegExp("filter\\s*:\\s*[^;\\n]*" + "bl" + "ur", "i"),
  },
  { label: "blur function call", re: new RegExp("\\bbl" + "ur\\s*\\(", "i") },
];

const FORBIDDEN_LEGACY_PATTERNS = [
  { label: "legacy webkit prefix", re: new RegExp("-web" + "kit-", "i") },
  { label: "legacy moz prefix", re: new RegExp("-mo" + "z-", "i") },
  { label: "legacy ms prefix", re: new RegExp("-m" + "s-", "i") },
  { label: "legacy o prefix", re: new RegExp("(^|[^a-z])-" + "o-[a-z]", "i") },
];

const FORBIDDEN_CLOCK_RE = new RegExp(
  "(corner[_-]?clock|wall[_-]?clock|\\bclock\\b|date\\.now|tolocaletimestring)",
  "i",
);

const VIEWPORT = { width: 1920, height: 1080, surface_epoch: 1 };

const SAMPLE_MEDIA = [
  {
    id: "m1",
    provider: "demo",
    kind: "Movie",
    title: "Alpine Drift",
    category: "Drama",
    poster_asset: null,
    duration_sec: 5400,
    drm_scheme: "None",
  },
  {
    id: "m2",
    provider: "demo",
    kind: "Movie",
    title: "Solar Harbor",
    category: "Sci-Fi",
    poster_asset: null,
    duration_sec: 6120,
    drm_scheme: "None",
  },
  {
    id: "m3",
    provider: "demo",
    kind: "Episode",
    title: "Night Signal",
    category: "Drama",
    poster_asset: null,
    duration_sec: 2700,
    drm_scheme: "None",
  },
];

const SETTINGS_SECTIONS = [
  { id: "audio", label: "Audio", items: ["output", "volume"] },
  { id: "display", label: "Display", items: ["resolution", "overscan"] },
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

function assertNoForbiddenStylesOrPrefixes(value, context) {
  const text = typeof value === "string" ? value : JSON.stringify(value);
  for (const { label, re } of FORBIDDEN_STYLE_PATTERNS) {
    assert.ok(!re.test(text), `Forbidden ${label} found in ${context}`);
  }
  for (const { label, re } of FORBIDDEN_LEGACY_PATTERNS) {
    assert.ok(!re.test(text), `Forbidden ${label} found in ${context}`);
  }
}

function assertValidUiFrame(frame, context) {
  assert.ok(frame && typeof frame === "object", `${context}: frame must be an object`);
  assert.equal(typeof frame.frame_id, "number", `${context}: frame_id must be a number`);
  assert.ok(frame.frame_id >= 1, `${context}: frame_id must be >= 1`);
  assert.equal(frame.surface_epoch, VIEWPORT.surface_epoch, `${context}: surface_epoch mismatch`);
  assert.deepEqual(frame.viewport, {
    x: 0,
    y: 0,
    width: VIEWPORT.width,
    height: VIEWPORT.height,
  }, `${context}: viewport mismatch`);
  assert.ok(Array.isArray(frame.dirty_rects), `${context}: dirty_rects must be an array`);
  assert.ok(Array.isArray(frame.ops) && frame.ops.length > 0, `${context}: ops must be non-empty`);
  assertNoForbiddenStylesOrPrefixes(frame, `${context} UiFrame`);
}

function makeSimulator(transport = createFakeKernelTransport()) {
  return createUiSimulator({
    viewport: VIEWPORT,
    items: SAMPLE_MEDIA,
    sections: SETTINGS_SECTIONS,
    transport,
  });
}

test("createFakeKernelTransport implements KernelTransport offline and interoperates with ui-kernel-client", async () => {
  const transport = createFakeKernelTransport();
  assert.ok(Array.isArray(transport.sent), "transport.sent must be an array");

  const client = createKernelClient(transport);
  const received = [];
  const unsubscribe = client.subscribe((event) => {
    received.push(event);
  });

  await client.send({ Play: { media_id: "m1", gen: 3 } });
  assert.deepEqual(transport.sent, [{ Play: { media_id: "m1", gen: 3 } }]);

  transport.emit({
    PlaybackState: {
      state_rev: 1,
      snapshot: {
        phase: "Playing",
        gen: 3,
        media_id: "m1",
        position_sec: 15,
      },
    },
  });
  transport.emit({
    AudioState: {
      state_rev: 1,
      snapshot: {
        volume_pct: 75,
        muted: false,
        active_route: { kind: "Preferred", device_id: "hw:0", label: "TV Speaker" },
        is_fallback: false,
      },
    },
  });

  assert.equal(received.length, 2);
  assert.deepEqual(client.getPlaybackSnapshot(), {
    phase: "Playing",
    gen: 3,
    media_id: "m1",
    position_sec: 15,
  });
  assert.deepEqual(client.getAudioSnapshot(), {
    volume_pct: 75,
    muted: false,
    active_route: { kind: "Preferred", device_id: "hw:0", label: "TV Speaker" },
    is_fallback: false,
  });

  unsubscribe();
  transport.emit({ Toast: { kind: "Info", message: "ignored after unsubscribe" } });
  assert.equal(received.length, 2);

  client.dispose();
});

test("createUiSimulator mounts all 6 screens into ui-react-host with valid UiFrames", () => {
  const transport = createFakeKernelTransport();
  const sim = makeSimulator(transport);

  transport.emit({
    PlaybackState: {
      state_rev: 1,
      snapshot: {
        phase: "Playing",
        gen: 7,
        media_id: "m1",
        position_sec: 120,
      },
    },
  });
  transport.emit({
    AudioState: {
      state_rev: 1,
      snapshot: {
        volume_pct: 80,
        muted: false,
        active_route: { kind: "Hdmi", device_id: "hdmi:0", label: "Living Room HDMI" },
        is_fallback: false,
      },
    },
  });

  const home = sim.mountScreen("Home");
  assert.equal(home.screen.screen, "Home");
  assertValidUiFrame(home.frame, "Home");
  assertNoForbiddenStylesOrPrefixes(home.screen, "Home screen");

  const catalog = sim.mountScreen("Catalog", { filter: { category: "Drama" } });
  assert.equal(catalog.screen.screen, "Catalog");
  assert.equal(catalog.screen.viewModel.total, 2);
  assertValidUiFrame(catalog.frame, "Catalog");
  assertNoForbiddenStylesOrPrefixes(catalog.screen, "Catalog screen");

  const search = sim.mountScreen("Search", { query: "Solar" });
  assert.equal(search.screen.screen, "Search");
  assert.equal(search.screen.results.length, 1);
  assertValidUiFrame(search.frame, "Search");
  assertNoForbiddenStylesOrPrefixes(search.screen, "Search screen");

  const settings = sim.mountScreen("Settings");
  assert.equal(settings.screen.screen, "Settings");
  assert.equal(settings.screen.activePane, "rail");
  assertValidUiFrame(settings.frame, "Settings");
  assertNoForbiddenStylesOrPrefixes(settings.screen, "Settings screen");

  const player = sim.mountScreen("Player");
  assert.equal(player.screen.screen, "Player");
  assert.equal(player.screen.hasCornerClock, false);
  assertValidUiFrame(player.frame, "Player");
  assertNoForbiddenStylesOrPrefixes(player.screen, "Player screen");

  const error = sim.mountScreen("Error", {
    title: "Playback Failed",
    message: "Stream unavailable",
    retryLabel: "Retry",
  });
  assert.equal(error.screen.screen, "Error");
  assertValidUiFrame(error.frame, "Error");
  assertNoForbiddenStylesOrPrefixes(error.screen, "Error screen");

  const empty = sim.mountScreen("Empty", {
    title: "Nothing here",
    message: "Try another filter",
  });
  assert.equal(empty.screen.screen, "Empty");
  assertValidUiFrame(empty.frame, "Empty");
  assertNoForbiddenStylesOrPrefixes(empty.screen, "Empty screen");

  sim.dispose();
});

test("createUiSimulator handles 2-pane Settings D-pad navigation via ui-focus", () => {
  const sim = makeSimulator();

  const initial = sim.mountScreen("Settings");
  assert.equal(initial.screen.screen, "Settings");
  assert.equal(initial.screen.activePane, "rail");
  assert.equal(initial.screen.rail.items[0].focused, true);
  assert.equal(initial.screen.rail.items[1].focused, false);

  const afterDown = sim.dispatchKey("Down");
  assert.equal(afterDown.focus.activePane, "rail");
  assert.equal(afterDown.focus.railIndex, 1);
  assert.equal(afterDown.command, null);
  assert.equal(afterDown.screen.rail.items[1].focused, true);
  assertValidUiFrame(afterDown.frame, "Settings after Down");

  const afterRight = sim.dispatchKey("Right");
  assert.equal(afterRight.focus.activePane, "detail");
  assert.equal(afterRight.focus.detailIndex, 0);
  assert.equal(afterRight.command, null);
  assert.equal(afterRight.screen.detail.active, true);
  assert.equal(afterRight.screen.detail.items[0].focused, true);
  assertValidUiFrame(afterRight.frame, "Settings after Right");

  const afterLeft = sim.dispatchKey("Left");
  assert.equal(afterLeft.focus.activePane, "rail");
  assert.equal(afterLeft.command, null);
  assertValidUiFrame(afterLeft.frame, "Settings after Left");

  sim.dispose();
});

test("Player screen has NO corner clock and Back emits Stop command to transport", async () => {
  const transport = createFakeKernelTransport();
  const sim = makeSimulator(transport);

  transport.emit({
    PlaybackState: {
      state_rev: 2,
      snapshot: {
        phase: "Playing",
        gen: 9,
        media_id: "m1",
        position_sec: 42,
      },
    },
  });

  const player = sim.mountScreen("Player");
  assert.equal(player.screen.screen, "Player");
  assert.equal(player.screen.hasCornerClock, false);
  assert.ok(
    !FORBIDDEN_CLOCK_RE.test(JSON.stringify({ ...player.screen, hasCornerClock: undefined })),
    "Player screen must NOT expose any corner clock or wall-clock readout",
  );
  assert.ok(
    !FORBIDDEN_CLOCK_RE.test(JSON.stringify(player.frame)),
    "Player UiFrame must NOT expose any corner clock or wall-clock readout",
  );

  const backResult = sim.dispatchKey("Back");
  await Promise.resolve();
  assert.deepEqual(backResult.command, { Stop: { expected_gen: 9 } });
  assert.ok(
    transport.sent.some((cmd) => cmd.Stop?.expected_gen === 9),
    "Back during playback must send Stop({ expected_gen: 9 }) to FakeKernelTransport",
  );

  sim.dispose();
});

test("ui-simulator src and package.json contain zero forbidden blur or legacy-prefix literals", () => {
  const targets = [
    path.join(PKG_ROOT, "package.json"),
    ...listFilesRecursive(SRC_DIR),
  ].filter((f) => fs.existsSync(f));

  assert.ok(targets.length > 0, "Expected files to scan in ui-simulator");

  for (const file of targets) {
    const text = fs.readFileSync(file, "utf8");
    const rel = path.relative(PKG_ROOT, file);
    assertNoForbiddenStylesOrPrefixes(text, rel);
  }
});
