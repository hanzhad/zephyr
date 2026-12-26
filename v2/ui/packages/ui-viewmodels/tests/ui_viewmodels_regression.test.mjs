import test from "node:test";
import assert from "node:assert/strict";

import {
  selectPlayerViewModel,
  selectCatalogViewModel,
} from "../src/index.ts";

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

test('selectCatalogViewModel preserves multiple items under category "__proto__" as an own enumerable property', () => {
  const items = [
    makeMediaItem({ id: "p1", title: "First", category: "__proto__" }),
    makeMediaItem({ id: "p2", title: "Second", category: "__proto__" }),
    makeMediaItem({ id: "c1", title: "Ctor", category: "constructor" }),
  ];

  const vm = selectCatalogViewModel(items);

  assert.equal(vm.total, 3);
  assert.equal(Object.prototype.hasOwnProperty.call(vm.groups, "__proto__"), true);
  assert.equal(Object.prototype.hasOwnProperty.call(vm.groups, "constructor"), true);
  assert.deepEqual(Object.keys(vm.groups).sort(), ["__proto__", "constructor"]);
  assert.deepEqual(
    vm.groups["__proto__"].map((i) => i.id),
    ["p1", "p2"],
  );
  assert.deepEqual(
    vm.groups["constructor"].map((i) => i.id),
    ["c1"],
  );
  assert.equal(Object.getPrototypeOf(vm.groups), Object.prototype);
});

test("selectPlayerViewModel returns null title and duration_sec when mediaItem does not match snapshot.media_id", () => {
  const staleMedia = makeMediaItem({
    id: "movie-1",
    title: "Solaris",
    duration_sec: 9960,
  });

  const mismatchedSnapshot = makePlaybackSnapshot({
    phase: "Playing",
    gen: 8,
    media_id: "movie-2",
    position_sec: 42,
  });
  const mismatchedVm = selectPlayerViewModel(mismatchedSnapshot, staleMedia);
  assert.equal(mismatchedVm.media_id, "movie-2");
  assert.equal(mismatchedVm.title, null);
  assert.equal(mismatchedVm.duration_sec, null);

  const idleSnapshot = makePlaybackSnapshot({
    phase: "Idle",
    gen: 9,
    media_id: null,
    position_sec: 0,
  });
  const idleVm = selectPlayerViewModel(idleSnapshot, staleMedia);
  assert.equal(idleVm.media_id, null);
  assert.equal(idleVm.title, null);
  assert.equal(idleVm.duration_sec, null);
});