/**
 * Acceptance tests for v2/ui/packages/ui-viewmodels.
 *
 * Expected pure selector exports from ../src/index.ts:
 *
 * 1. selectPlayerViewModel(snapshot: PlaybackSnapshot, mediaItem?: MediaItem | null)
 *    Returns:
 *      {
 *        phase: PlaybackPhase,
 *        gen: number,
 *        media_id: string | null,
 *        title: string | null,
 *        position_sec: number,
 *        duration_sec: number | null,
 *      }
 *    Contract: MUST NEVER expose a wall-clock field or read system time.
 *
 * 2. selectAudioViewModel(snapshot: AudioSnapshot, events?: CoreEvent[])
 *    Returns:
 *      {
 *        active_route: AudioRoute,
 *        volume_pct: number,
 *        muted: boolean,
 *        is_fallback: boolean,
 *        show_fallback_toast: boolean,
 *        fallback_message: string | null,
 *      }
 *
 * 3. selectCatalogViewModel(
 *      items: MediaItem[],
 *      filter?: { kind?: MediaKind; category?: string; query?: string }
 *    )
 *    Returns:
 *      {
 *        items: MediaItem[],
 *        groups: Record<string, MediaItem[]>,
 *        total: number,
 *      }
 *    Contract: Items with category === null are grouped under "Uncategorized".
 */

import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

import {
  selectPlayerViewModel,
  selectAudioViewModel,
  selectCatalogViewModel,
} from "../src/index.ts";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const PKG_ROOT = path.resolve(__dirname, "..");
const SRC_DIR = path.join(PKG_ROOT, "src");

const FORBIDDEN_CLOCK_KEY_RE =
  /clock|wall|timestamp|\bnow\b|date|local.?time|time.?of.?day|current.?time|\butc\b|epoch.?ms/i;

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

function makeMediaItem(overrides = {}) {
  return {
    id: "movie-1",
    provider: "demo",
    kind: "Movie",
    title: "Solaris",
    category: "Sci-Fi",
    poster_asset: "asset-solaris",
    duration_sec: 9960,
    drm_scheme: "None",
    ...overrides,
  };
}

function makePlaybackSnapshot(overrides = {}) {
  return {
    phase: "Playing",
    gen: 7,
    media_id: "movie-1",
    position_sec: 125,
    ...overrides,
  };
}

function makeAudioSnapshot(overrides = {}) {
  return {
    volume_pct: 65,
    muted: false,
    active_route: {
      kind: "Hdmi",
      device_id: "hdmi-0",
      label: "Living Room HDMI",
    },
    is_fallback: false,
    ...overrides,
  };
}

test("selectPlayerViewModel maps position, duration, phase, and never exposes a wall-clock field", () => {
  const snapshot = makePlaybackSnapshot({
    phase: "Playing",
    gen: 7,
    media_id: "movie-1",
    position_sec: 125,
  });
  const media = makeMediaItem({
    id: "movie-1",
    title: "Solaris",
    duration_sec: 9960,
  });

  const vm = selectPlayerViewModel(snapshot, media);

  assert.equal(vm.phase, "Playing");
  assert.equal(vm.gen, 7);
  assert.equal(vm.media_id, "movie-1");
  assert.equal(vm.title, "Solaris");
  assert.equal(vm.position_sec, 125);
  assert.equal(vm.duration_sec, 9960);

  for (const key of Object.keys(vm)) {
    assert.ok(
      !FORBIDDEN_CLOCK_KEY_RE.test(key),
      `Player OSD view model must not expose wall-clock field "${key}"`,
    );
  }
});

test("selectPlayerViewModel handles Idle/Paused/Error phases and missing mediaItem cleanly", () => {
  const idleSnapshot = makePlaybackSnapshot({
    phase: "Idle",
    gen: 0,
    media_id: null,
    position_sec: 0,
  });
  const idleVm = selectPlayerViewModel(idleSnapshot);

  assert.equal(idleVm.phase, "Idle");
  assert.equal(idleVm.gen, 0);
  assert.equal(idleVm.media_id, null);
  assert.equal(idleVm.title, null);
  assert.equal(idleVm.position_sec, 0);
  assert.equal(idleVm.duration_sec, null);

  for (const phase of ["Resolving", "Paused", "Error"]) {
    const vm = selectPlayerViewModel(
      makePlaybackSnapshot({ phase, position_sec: 42 }),
      makeMediaItem({ duration_sec: null }),
    );
    assert.equal(vm.phase, phase);
    assert.equal(vm.position_sec, 42);
    assert.equal(vm.duration_sec, null);
    for (const key of Object.keys(vm)) {
      assert.ok(
        !FORBIDDEN_CLOCK_KEY_RE.test(key),
        `Player OSD view model must not expose wall-clock field "${key}"`,
      );
    }
  }
});

test("selectPlayerViewModel is pure and deterministic without mutating inputs", () => {
  const snapshot = makePlaybackSnapshot();
  const media = makeMediaItem();
  const snapshotCopy = structuredClone(snapshot);
  const mediaCopy = structuredClone(media);

  const first = selectPlayerViewModel(snapshot, media);
  const second = selectPlayerViewModel(snapshot, media);

  assert.deepEqual(first, second);
  assert.deepEqual(snapshot, snapshotCopy);
  assert.deepEqual(media, mediaCopy);
});

test("selectAudioViewModel maps active route, volume, mute, and fallback toast flag", () => {
  const normalSnapshot = makeAudioSnapshot({
    volume_pct: 40,
    muted: true,
    is_fallback: false,
    active_route: {
      kind: "Bluetooth",
      device_id: "bt-1",
      label: "Headphones",
    },
  });

  const normalVm = selectAudioViewModel(normalSnapshot, [
    { Toast: { kind: "Info", message: "Connected" } },
    { HardwareKey: "VolumeUp" },
  ]);

  assert.deepEqual(normalVm.active_route, {
    kind: "Bluetooth",
    device_id: "bt-1",
    label: "Headphones",
  });
  assert.equal(normalVm.volume_pct, 40);
  assert.equal(normalVm.muted, true);
  assert.equal(normalVm.is_fallback, false);
  assert.equal(normalVm.show_fallback_toast, false);
  assert.equal(normalVm.fallback_message, null);

  const defaultEventsVm = selectAudioViewModel(normalSnapshot);
  assert.equal(defaultEventsVm.show_fallback_toast, false);
  assert.equal(defaultEventsVm.fallback_message, null);
});

test("selectAudioViewModel sets fallback toast flag from snapshot.is_fallback or AudioFallback event", () => {
  const fallbackSnapshot = makeAudioSnapshot({ is_fallback: true });
  const fromSnapshotVm = selectAudioViewModel(fallbackSnapshot, []);
  assert.equal(fromSnapshotVm.is_fallback, true);
  assert.equal(fromSnapshotVm.show_fallback_toast, true);
  assert.equal(fromSnapshotVm.fallback_message, null);

  const healthySnapshot = makeAudioSnapshot({ is_fallback: false });
  const fromEventVm = selectAudioViewModel(healthySnapshot, [
    { Toast: { kind: "Warning", message: "Buffering" } },
    {
      Toast: {
        kind: "AudioFallback",
        message: "Switched to HDMI after Bluetooth disconnect",
      },
    },
  ]);
  assert.equal(fromEventVm.is_fallback, false);
  assert.equal(fromEventVm.show_fallback_toast, true);
  assert.equal(
    fromEventVm.fallback_message,
    "Switched to HDMI after Bluetooth disconnect",
  );
});

test("selectCatalogViewModel groups items by category and uses Uncategorized for null", () => {
  const items = [
    makeMediaItem({ id: "m1", kind: "Movie", title: "Dune", category: "Sci-Fi" }),
    makeMediaItem({ id: "m2", kind: "Movie", title: "Arrival", category: "Sci-Fi" }),
    makeMediaItem({
      id: "c1",
      kind: "LiveChannel",
      title: "News 24",
      category: "News",
      duration_sec: null,
    }),
    makeMediaItem({
      id: "e1",
      kind: "Episode",
      title: "Pilot",
      category: null,
      duration_sec: 2700,
    }),
  ];
  const itemsCopy = structuredClone(items);

  const vm = selectCatalogViewModel(items);

  assert.equal(vm.total, 4);
  assert.equal(vm.items.length, 4);
  assert.deepEqual(Object.keys(vm.groups).sort(), [
    "News",
    "Sci-Fi",
    "Uncategorized",
  ]);
  assert.deepEqual(
    vm.groups["Sci-Fi"].map((i) => i.id),
    ["m1", "m2"],
  );
  assert.deepEqual(
    vm.groups.News.map((i) => i.id),
    ["c1"],
  );
  assert.deepEqual(
    vm.groups.Uncategorized.map((i) => i.id),
    ["e1"],
  );
  assert.deepEqual(items, itemsCopy);
});

test("selectCatalogViewModel filters by kind, category, and case-insensitive title query", () => {
  const items = [
    makeMediaItem({ id: "m1", kind: "Movie", title: "Star Wars", category: "Sci-Fi" }),
    makeMediaItem({ id: "s1", kind: "Series", title: "Star Trek", category: "Sci-Fi" }),
    makeMediaItem({ id: "m2", kind: "Movie", title: "Heat", category: "Drama" }),
  ];

  const byKind = selectCatalogViewModel(items, { kind: "Movie" });
  assert.equal(byKind.total, 2);
  assert.deepEqual(
    byKind.items.map((i) => i.id),
    ["m1", "m2"],
  );
  assert.deepEqual(Object.keys(byKind.groups).sort(), ["Drama", "Sci-Fi"]);

  const byCategoryAndQuery = selectCatalogViewModel(items, {
    category: "Sci-Fi",
    query: "trek",
  });
  assert.equal(byCategoryAndQuery.total, 1);
  assert.equal(byCategoryAndQuery.items[0].id, "s1");
  assert.deepEqual(Object.keys(byCategoryAndQuery.groups), ["Sci-Fi"]);

  const empty = selectCatalogViewModel(items, { query: "nonexistent" });
  assert.equal(empty.total, 0);
  assert.deepEqual(empty.items, []);
  assert.deepEqual(empty.groups, {});
});

test("ui-viewmodels sources contain zero wall-clock reads and zero forbidden tokens", () => {
  const files = listFilesRecursive(SRC_DIR);
  assert.ok(files.length > 0, `Expected source files under ${SRC_DIR}`);

  for (const file of files) {
    const text = fs.readFileSync(file, "utf8");
    const rel = path.relative(PKG_ROOT, file);

    assert.ok(
      !/\bDate\.now\b|\bnew\s+Date\b|\bperformance\.now\b/.test(text),
      `Forbidden system clock read found in ${rel}`,
    );
    assert.ok(
      !text.includes("zephyr-"),
      `Forbidden legacy prefix found in ${rel}`,
    );
    assert.ok(
      !/backdrop-filter/i.test(text),
      `Forbidden CSS backdrop filter found in ${rel}`,
    );
    assert.ok(!/blur\s*\(/i.test(text), `Forbidden blur function found in ${rel}`);
  }
});
