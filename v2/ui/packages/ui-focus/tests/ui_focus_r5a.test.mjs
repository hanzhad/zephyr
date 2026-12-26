import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { createFocusState, handleKey } from "../src/index.ts";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const SRC_FILE = path.resolve(__dirname, "..", "src", "index.ts");

function makeSettingsState(overrides = {}) {
  return createFocusState({
    routeStack: [
      { screen: "Home", railId: "featured", cardIndex: 2, itemKey: "movie-42" },
      { screen: "Settings", railId: "settings-rail", cardIndex: 0, itemKey: "audio" },
    ],
    activePane: "rail",
    railIndex: 0,
    detailIndex: 0,
    playbackPhase: "Idle",
    playbackGen: 1,
    sections: [
      { id: "audio", items: ["output", "volume", "eq"] },
      { id: "display", items: ["resolution", "hdr", "overscan"] },
      { id: "network", items: ["wifi", "status"] },
    ],
    ...overrides,
  });
}

test("PlaybackPhase type union includes Buffering", () => {
  const src = fs.readFileSync(SRC_FILE, "utf8");
  const match = src.match(/export\s+type\s+PlaybackPhase\s*=\s*([^;]+);/);
  assert.ok(match, "Expected exported PlaybackPhase type union");
  assert.match(
    match[1],
    /"Buffering"/,
    'Expected PlaybackPhase union to include "Buffering"',
  );
});

test("Route interface carries screen, railId, cardIndex, and itemKey", () => {
  const src = fs.readFileSync(SRC_FILE, "utf8");
  const match = src.match(/export\s+interface\s+Route\s*\{([^}]+)\}/);
  assert.ok(match, "Expected exported Route interface");
  for (const field of ["screen", "railId", "cardIndex", "itemKey"]) {
    assert.match(
      match[1],
      new RegExp(`\\b${field}\\b`),
      `Expected Route interface to declare "${field}"`,
    );
  }
});

test("createFocusState initializes focusMemory as a cloned Record<string, number>", () => {
  const defaults = createFocusState();
  assert.equal(typeof defaults.focusMemory, "object");
  assert.ok(defaults.focusMemory !== null);
  assert.deepEqual(defaults.focusMemory, {});

  const inputMemory = { audio: 2, display: 1 };
  const state = createFocusState({ focusMemory: inputMemory });
  assert.deepEqual(state.focusMemory, { audio: 2, display: 1 });
  inputMemory.audio = 0;
  assert.equal(state.focusMemory.audio, 2, "focusMemory must be cloned from overrides");
});

test("Settings UP/DOWN stays in rail; RIGHT/Select restores focusMemory[categoryId]; LEFT/Back in detail returns to rail without popping routeStack", () => {
  let state = makeSettingsState({
    activePane: "rail",
    railIndex: 0,
    focusMemory: { audio: 2, display: 1 },
  });

  // UP/DOWN stays in rail
  ({ state } = handleKey(state, "Down"));
  assert.equal(state.activePane, "rail");
  assert.equal(state.railIndex, 1);

  ({ state } = handleKey(state, "Up"));
  assert.equal(state.activePane, "rail");
  assert.equal(state.railIndex, 0);

  // RIGHT enters detail restoring focusMemory["audio"] === 2
  ({ state } = handleKey(state, "Right"));
  assert.equal(state.activePane, "detail");
  assert.equal(state.detailIndex, 2);
  assert.equal(state.routeStack.length, 2);

  // LEFT in detail returns to rail without popping routeStack
  ({ state } = handleKey(state, "Left"));
  assert.equal(state.activePane, "rail");
  assert.equal(state.railIndex, 0);
  assert.equal(state.routeStack.length, 2);

  // Move to display category and enter detail with Select -> restores focusMemory["display"] === 1
  ({ state } = handleKey(state, "Down"));
  assert.equal(state.activePane, "rail");
  assert.equal(state.railIndex, 1);

  ({ state } = handleKey(state, "Select"));
  assert.equal(state.activePane, "detail");
  assert.equal(state.detailIndex, 1);

  // Move down inside display detail -> updates focusMemory["display"] to 2
  ({ state } = handleKey(state, "Down"));
  assert.equal(state.detailIndex, 2);
  assert.equal(state.focusMemory.display, 2);

  // Back in detail (while Idle) returns to rail without popping routeStack
  const backInDetail = handleKey(state, "Back");
  assert.equal(backInDetail.command, null);
  assert.equal(backInDetail.state.activePane, "rail");
  assert.equal(backInDetail.state.railIndex, 1);
  assert.equal(backInDetail.state.routeStack.length, 2);

  // Re-entering display detail restores updated focusMemory["display"] === 2
  const reenter = handleKey(backInDetail.state, "Right");
  assert.equal(reenter.state.activePane, "detail");
  assert.equal(reenter.state.detailIndex, 2);
});

for (const phase of ["Resolving", "Buffering", "Playing", "Paused"]) {
  test(`Back during ${phase} emits Stop without mutating routeStack`, () => {
    const initial = makeSettingsState({
      activePane: "detail",
      playbackPhase: phase,
      playbackGen: 99,
    });
    const snapshot = structuredClone(initial.routeStack);

    const result = handleKey(initial, "Back");

    assert.deepEqual(result.command, { Stop: { expected_gen: 99 } });
    assert.deepEqual(result.state.routeStack, snapshot);
    assert.equal(result.state.activePane, "detail");
  });
}

test("Back in Idle from rail pops routeStack restoring exact (railId, cardIndex, itemKey)", () => {
  const initial = makeSettingsState({
    activePane: "rail",
    playbackPhase: "Idle",
    routeStack: [
      { screen: "Home", railId: "continue-watching", cardIndex: 3, itemKey: "ep-107" },
      { screen: "Details", railId: "details-actions", cardIndex: 1, itemKey: "play-btn" },
    ],
  });

  const result = handleKey(initial, "Back");

  assert.equal(result.command, null);
  assert.equal(result.state.routeStack.length, 1);
  assert.deepEqual(result.state.routeStack[0], {
    screen: "Home",
    railId: "continue-watching",
    cardIndex: 3,
    itemKey: "ep-107",
  });
});
