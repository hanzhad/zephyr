import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { createFocusState, handleKey } from "../src/index.ts";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const PKG_ROOT = path.resolve(__dirname, "..");
const SRC_DIR = path.join(PKG_ROOT, "src");

function makeSettingsState(overrides = {}) {
  return createFocusState({
    routeStack: [{ screen: "Home" }, { screen: "Settings" }],
    activePane: "rail",
    railIndex: 0,
    detailIndex: 0,
    playbackPhase: "Idle",
    playbackGen: 0,
    sections: [
      { id: "audio", items: ["output", "volume", "mute"] },
      { id: "display", items: ["resolution", "overscan"] },
      { id: "network", items: ["status"] },
    ],
    ...overrides,
  });
}

test("createFocusState returns pure initial state with defaults", () => {
  const state = createFocusState();
  assert.ok(Array.isArray(state.routeStack), "routeStack must be an array");
  assert.ok(state.routeStack.length >= 1, "routeStack must have a root route");
  assert.equal(state.activePane, "rail");
  assert.equal(state.railIndex, 0);
  assert.equal(state.detailIndex, 0);
  assert.equal(state.playbackPhase, "Idle");
  assert.equal(state.playbackGen, 0);
});

test("handleKey is pure and does not mutate input state", () => {
  const initial = makeSettingsState();
  const snapshot = structuredClone(initial);
  const { state: next } = handleKey(initial, "Down");

  assert.deepEqual(initial, snapshot, "input state must not be mutated");
  assert.notEqual(next, initial, "next state should be a new object");
});

test("2-pane Settings rail navigation: Down/Up stay in rail without trapping in detail", () => {
  let state = makeSettingsState({ railIndex: 0, activePane: "rail" });

  ({ state } = handleKey(state, "Down"));
  assert.equal(state.activePane, "rail");
  assert.equal(state.railIndex, 1);

  ({ state } = handleKey(state, "Down"));
  assert.equal(state.activePane, "rail");
  assert.equal(state.railIndex, 2);

  // Down at last rail item clamps instead of jumping into detail pane.
  ({ state } = handleKey(state, "Down"));
  assert.equal(state.activePane, "rail");
  assert.equal(state.railIndex, 2);

  ({ state } = handleKey(state, "Up"));
  assert.equal(state.activePane, "rail");
  assert.equal(state.railIndex, 1);

  ({ state } = handleKey(state, "Up"));
  assert.equal(state.activePane, "rail");
  assert.equal(state.railIndex, 0);

  // Up at first rail item clamps at 0.
  ({ state } = handleKey(state, "Up"));
  assert.equal(state.activePane, "rail");
  assert.equal(state.railIndex, 0);
});

test("2-pane Settings: Right enters detail pane, Up/Down move within section, Left returns to rail", () => {
  let state = makeSettingsState({ railIndex: 1, activePane: "rail" });

  // Enter detail pane via Right.
  ({ state } = handleKey(state, "Right"));
  assert.equal(state.activePane, "detail");
  assert.equal(state.railIndex, 1);
  assert.equal(state.detailIndex, 0);

  // Move inside detail pane (section "display" has 2 items).
  ({ state } = handleKey(state, "Down"));
  assert.equal(state.activePane, "detail");
  assert.equal(state.detailIndex, 1);

  // Clamp at end of section detail items.
  ({ state } = handleKey(state, "Down"));
  assert.equal(state.activePane, "detail");
  assert.equal(state.detailIndex, 1);

  ({ state } = handleKey(state, "Up"));
  assert.equal(state.activePane, "detail");
  assert.equal(state.detailIndex, 0);

  // Return to rail via Left, preserving railIndex.
  ({ state } = handleKey(state, "Left"));
  assert.equal(state.activePane, "rail");
  assert.equal(state.railIndex, 1);
});

test("2-pane Settings: Select in rail enters detail pane", () => {
  const initial = makeSettingsState({ railIndex: 0, activePane: "rail" });
  const { state, command } = handleKey(initial, "Select");

  assert.equal(state.activePane, "detail");
  assert.equal(state.railIndex, 0);
  assert.equal(state.detailIndex, 0);
  assert.equal(command, null);
});

test("BACK during Resolving dispatches Stop { expected_gen } without popping routeStack", () => {
  const initial = makeSettingsState({
    playbackPhase: "Resolving",
    playbackGen: 7,
  });
  const result = handleKey(initial, "Back");

  assert.deepEqual(result.command, { Stop: { expected_gen: 7 } });
  assert.deepEqual(result.state.routeStack, initial.routeStack);
  assert.equal(result.state.routeStack.length, 2);
});

test("BACK during Playing dispatches Stop { expected_gen } without popping routeStack", () => {
  const initial = makeSettingsState({
    playbackPhase: "Playing",
    playbackGen: 42,
  });
  const result = handleKey(initial, "Back");

  assert.deepEqual(result.command, { Stop: { expected_gen: 42 } });
  assert.deepEqual(result.state.routeStack, initial.routeStack);
  assert.equal(result.state.routeStack.length, 2);
});

test("BACK during Paused dispatches Stop { expected_gen } without popping routeStack", () => {
  const initial = makeSettingsState({
    playbackPhase: "Paused",
    playbackGen: 15,
  });
  const result = handleKey(initial, "Back");

  assert.deepEqual(result.command, { Stop: { expected_gen: 15 } });
  assert.deepEqual(result.state.routeStack, initial.routeStack);
});

test("BACK in Idle pops routeStack when depth > 1 and emits no Stop command", () => {
  const initial = makeSettingsState({
    playbackPhase: "Idle",
    activePane: "rail",
    routeStack: [{ screen: "Home" }, { screen: "Settings" }],
  });
  const result = handleKey(initial, "Back");

  assert.equal(result.command, null);
  assert.deepEqual(result.state.routeStack, [{ screen: "Home" }]);
  assert.equal(result.state.routeStack.length, 1);
});

test("BACK in Idle at root route does not underflow routeStack", () => {
  const initial = makeSettingsState({
    playbackPhase: "Idle",
    activePane: "rail",
    routeStack: [{ screen: "Home" }],
  });
  const result = handleKey(initial, "Back");

  assert.equal(result.command, null);
  assert.deepEqual(result.state.routeStack, [{ screen: "Home" }]);
  assert.equal(result.state.routeStack.length, 1);
});

test("ui-focus contains zero legacy zephyr- prefix and zero backdrop-filter or blur(", () => {
  const targets = [
    path.join(PKG_ROOT, "package.json"),
    ...fs
      .readdirSync(SRC_DIR, { withFileTypes: true })
      .filter((e) => e.isFile())
      .map((e) => path.join(SRC_DIR, e.name)),
  ];

  for (const file of targets) {
    const text = fs.readFileSync(file, "utf8");
    const rel = path.relative(PKG_ROOT, file);
    assert.ok(
      !text.includes("zephyr-"),
      `Forbidden "zephyr-" prefix found in ${rel}`,
    );
    assert.ok(
      !/backdrop-filter/i.test(text),
      `Forbidden "backdrop-filter" found in ${rel}`,
    );
    assert.ok(!/blur\s*\(/i.test(text), `Forbidden "blur(" found in ${rel}`);
  }
});