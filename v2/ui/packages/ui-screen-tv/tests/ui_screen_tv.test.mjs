import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { createFocusState, handleKey } from "../../ui-focus/src/index.ts";
import { createKernelClient } from "../../ui-kernel-client/src/index.ts";
import { createHostRoot } from "../../ui-react-host/src/index.ts";
import {
  selectAudioViewModel,
  selectCatalogViewModel,
  selectPlayerViewModel,
} from "../../ui-viewmodels/src/index.ts";
import {
  createHomeScreen,
  createCatalogScreen,
  createSearchScreen,
  createSettingsScreen,
  createPlayerScreen,
  createErrorScreen,
  createEmptyScreen,
  renderScreenToHostElement,
} from "../src/index.ts";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const PKG_ROOT = path.resolve(__dirname, "..");
const SRC_DIR = path.join(PKG_ROOT, "src");

// Dynamically construct forbidden pattern matchers so this file contains zero literal bans.
const FORBIDDEN_PATTERNS = [
  { label: "CSS backdrop filter", re: new RegExp("backdrop-" + "filter", "i") },
  { label: "JS backdrop filter", re: new RegExp("backdrop" + "Filter", "i") },
  {
    label: "CSS filter blur",
    re: new RegExp("filter\\s*:\\s*[^;\\n]*" + "blur", "i"),
  },
  { label: "blur function call", re: new RegExp("\\bbl" + "ur\\s*\\(", "i") },
];

const FORBIDDEN_CLOCK_RE = new RegExp(
  "(corner[_-]?clock|wall[_-]?clock|\\bclock\\b|date\\.now|tolocaletimestring)",
  "i",
);

const SAMPLE_MEDIA = [
  { id: "m1", kind: "Movie", title: "Alpine Drift", category: "Drama", duration_sec: 5400 },
  { id: "m2", kind: "Movie", title: "Solar Harbor", category: "Sci-Fi", duration_sec: 6120 },
  { id: "m3", kind: "Episode", title: "Night Signal", category: "Drama", duration_sec: 2700 },
];

const SETTINGS_SECTIONS = [
  { id: "audio", label: "Audio", items: ["output", "volume"] },
  { id: "display", label: "Display", items: ["resolution", "overscan"] },
];

const VIEWPORT = { width: 1920, height: 1080, surface_epoch: 1 };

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

function assertNoForbiddenStyles(value, context) {
  const text = typeof value === "string" ? value : JSON.stringify(value);
  for (const { label, re } of FORBIDDEN_PATTERNS) {
    assert.ok(!re.test(text), `Forbidden ${label} found in ${context}`);
  }
}

function createFakeTransport() {
  const listeners = new Set();
  const sent = [];
  return {
    sent,
    async send(cmd) {
      sent.push(cmd);
    },
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    emit(event) {
      for (const listener of [...listeners]) {
        listener(event);
      }
    },
  };
}

test("createHomeScreen builds focused TV rails with zero blur styles", () => {
  const focus = createFocusState({
    routeStack: [{ screen: "Home" }],
    activePane: "rail",
    railIndex: 0,
    detailIndex: 0,
    sections: [{ id: "featured", items: SAMPLE_MEDIA.map((m) => m.id) }],
  });

  const screen = createHomeScreen({
    items: SAMPLE_MEDIA,
    focus,
  });

  assert.equal(screen.kind, "screen");
  assert.equal(screen.screen, "Home");
  assert.ok(Array.isArray(screen.rails), "Home screen must expose rails array");
  assert.ok(screen.rails.length > 0, "Home screen must contain at least one rail");
  assert.equal(screen.rails[0].kind, "rail");
  assert.ok(screen.rails[0].items.length > 0, "Home rail must contain card items");
  assert.equal(screen.rails[0].items[0].kind, "card");
  assertNoForbiddenStyles(screen, "Home screen");
});

test("createCatalogScreen composes ui-viewmodels filtering and handles empty results", () => {
  const vm = selectCatalogViewModel(SAMPLE_MEDIA, { category: "Drama" });
  const screen = createCatalogScreen({
    items: SAMPLE_MEDIA,
    filter: { category: "Drama" },
    focus: createFocusState({ routeStack: [{ screen: "Catalog" }] }),
  });

  assert.equal(screen.kind, "screen");
  assert.equal(screen.screen, "Catalog");
  assert.equal(screen.viewModel.total, vm.total);
  assert.equal(screen.viewModel.total, 2);
  assert.ok(Array.isArray(screen.rails) && screen.rails.length > 0);
  assertNoForbiddenStyles(screen, "Catalog screen");

  const empty = createCatalogScreen({
    items: SAMPLE_MEDIA,
    filter: { category: "NonExistent" },
    focus: createFocusState({ routeStack: [{ screen: "Catalog" }] }),
  });
  assert.equal(empty.viewModel.total, 0);
  assert.equal(empty.emptyState?.screen, "Empty");
  assertNoForbiddenStyles(empty, "Catalog empty screen");
});

test("createSearchScreen filters items by query and reports empty state when unmatched", () => {
  const matched = createSearchScreen({
    items: SAMPLE_MEDIA,
    query: "solar",
    focus: createFocusState({ routeStack: [{ screen: "Search" }] }),
  });

  assert.equal(matched.kind, "screen");
  assert.equal(matched.screen, "Search");
  assert.equal(matched.query, "solar");
  assert.equal(matched.results.length, 1);
  assert.equal(matched.results[0].kind, "card");
  assert.equal(matched.results[0].title, "Solar Harbor");
  assertNoForbiddenStyles(matched, "Search screen (matched)");

  const unmatched = createSearchScreen({
    items: SAMPLE_MEDIA,
    query: "zzz-no-match",
    focus: createFocusState({ routeStack: [{ screen: "Search" }] }),
  });
  assert.equal(unmatched.results.length, 0);
  assert.equal(unmatched.emptyState?.screen, "Empty");
  assertNoForbiddenStyles(unmatched, "Search screen (unmatched)");
});

test("createSettingsScreen renders 2-pane rail + detail and tracks ui-focus transitions", () => {
  let focus = createFocusState({
    routeStack: [{ screen: "Home" }, { screen: "Settings" }],
    activePane: "rail",
    railIndex: 0,
    detailIndex: 0,
    sections: SETTINGS_SECTIONS.map((s) => ({ id: s.id, items: s.items })),
  });

  const onRail = createSettingsScreen({
    sections: SETTINGS_SECTIONS,
    focus,
  });

  assert.equal(onRail.kind, "screen");
  assert.equal(onRail.screen, "Settings");
  assert.equal(onRail.activePane, "rail");
  assert.equal(onRail.rail.items.length, 2);
  assert.equal(onRail.rail.items[0].focused, true);
  assert.equal(onRail.rail.items[1].focused, false);
  assert.ok(onRail.detail.items.every((item) => item.focused === false));
  assertNoForbiddenStyles(onRail, "Settings screen (rail focus)");

  ({ state: focus } = handleKey(focus, "Down"));
  ({ state: focus } = handleKey(focus, "Right"));

  const onDetail = createSettingsScreen({
    sections: SETTINGS_SECTIONS,
    focus,
  });

  assert.equal(onDetail.activePane, "detail");
  assert.equal(onDetail.rail.items[0].focused, false);
  assert.equal(onDetail.rail.items[1].focused, false);
  assert.equal(onDetail.detail.items[0].focused, true);
  assertNoForbiddenStyles(onDetail, "Settings screen (detail focus)");
});

test("createPlayerScreen binds kernel-client + viewmodels with NO corner clock and handles Back Stop", () => {
  const transport = createFakeTransport();
  const client = createKernelClient(transport);

  transport.emit({
    PlaybackState: {
      state_rev: 1,
      snapshot: {
        phase: "Playing",
        gen: 4,
        media_id: "m1",
        position_sec: 42,
      },
    },
  });
  transport.emit({
    AudioState: {
      state_rev: 1,
      snapshot: {
        volume_pct: 80,
        muted: false,
        active_route: { kind: "Speaker", device_id: "hw:0", label: "TV Speaker" },
        is_fallback: false,
      },
    },
  });

  const playerVm = selectPlayerViewModel(client.getPlaybackSnapshot(), SAMPLE_MEDIA[0]);
  const audioVm = selectAudioViewModel(client.getAudioSnapshot(), []);
  const focus = createFocusState({
    routeStack: [{ screen: "Home" }, { screen: "Player" }],
    playbackPhase: playerVm.phase,
    playbackGen: playerVm.gen,
  });

  const screen = createPlayerScreen({
    player: playerVm,
    audio: audioVm,
    focus,
  });

  assert.equal(screen.kind, "screen");
  assert.equal(screen.screen, "Player");
  assert.equal(screen.viewModel.media_id, "m1");
  assert.equal(screen.viewModel.title, "Alpine Drift");
  assert.equal(screen.viewModel.position_sec, 42);
  assert.equal(screen.hasCornerClock, false);
  assert.ok(
    !FORBIDDEN_CLOCK_RE.test(JSON.stringify({ ...screen, hasCornerClock: undefined })),
    "Player screen must NOT include any corner clock or wall-clock readout",
  );
  assertNoForbiddenStyles(screen, "Player screen");

  const backResult = handleKey(focus, "Back");
  assert.deepEqual(backResult.command, { Stop: { expected_gen: 4 } });

  client.dispose();
});

test("createErrorScreen and createEmptyScreen expose clear descriptors without blur", () => {
  const err = createErrorScreen({
    title: "Playback Failed",
    message: "Stream unavailable",
    retryLabel: "Retry",
  });
  assert.equal(err.kind, "screen");
  assert.equal(err.screen, "Error");
  assert.equal(err.message, "Stream unavailable");
  assert.equal(err.retryAction?.kind, "button");
  assertNoForbiddenStyles(err, "Error screen");

  const empty = createEmptyScreen({
    title: "Nothing here",
    message: "Try another filter",
  });
  assert.equal(empty.kind, "screen");
  assert.equal(empty.screen, "Empty");
  assert.equal(empty.title, "Nothing here");
  assertNoForbiddenStyles(empty, "Empty screen");
});

test("renderScreenToHostElement mounts into ui-react-host and emits a valid UiFrame", () => {
  const host = createHostRoot(VIEWPORT);
  const screen = createHomeScreen({
    items: SAMPLE_MEDIA,
    focus: createFocusState({
      routeStack: [{ screen: "Home" }],
      sections: [{ id: "featured", items: SAMPLE_MEDIA.map((m) => m.id) }],
    }),
  });

  const tree = renderScreenToHostElement(screen, VIEWPORT);
  assertNoForbiddenStyles(tree, "rendered HostElement tree");

  const frame = host.mount(tree);
  assert.equal(frame.surface_epoch, VIEWPORT.surface_epoch);
  assert.equal(frame.viewport.width, VIEWPORT.width);
  assert.equal(frame.viewport.height, VIEWPORT.height);
  assert.ok(Array.isArray(frame.ops) && frame.ops.length > 0, "Mounted UiFrame must emit draw ops");
  assertNoForbiddenStyles(frame, "mounted UiFrame");
});

test("ui-screen-tv src and package.json contain zero forbidden blur patterns", () => {
  const targets = [
    path.join(PKG_ROOT, "package.json"),
    ...listFilesRecursive(SRC_DIR),
  ].filter((f) => fs.existsSync(f));

  assert.ok(targets.length > 0, "Expected files to scan in ui-screen-tv");

  for (const file of targets) {
    const text = fs.readFileSync(file, "utf8");
    const rel = path.relative(PKG_ROOT, file);
    assertNoForbiddenStyles(text, rel);
  }
});
