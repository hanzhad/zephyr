import test from "node:test";
import assert from "node:assert/strict";

import { createFocusState } from "../../ui-focus/src/index.ts";
import { createHostRoot } from "../../ui-react-host/src/index.ts";
import {
  createHomeScreen,
  createSearchScreen,
  createSettingsScreen,
  renderScreenToHostElement,
} from "../src/index.ts";

const SAMPLE_MEDIA = [
  { id: "m1", kind: "Movie", title: "Alpine Drift", category: "Drama", duration_sec: 5400 },
  { id: "m2", kind: "Movie", title: "Solar Harbor", category: "Sci-Fi", duration_sec: 6120 },
  { id: "m3", kind: "Episode", title: "Night Signal", category: "Drama", duration_sec: 2700 },
];

const VIEWPORT = { width: 1920, height: 1080, surface_epoch: 1 };

function clampIndex(index, length) {
  return length <= 0 ? 0 : Math.max(0, Math.min(index, length - 1));
}

function collectNodesWithAncestor(node, ancestorTypes = []) {
  const out = [{ node, ancestorTypes }];
  if (Array.isArray(node.children)) {
    const next = [...ancestorTypes, node.type];
    for (const child of node.children) {
      out.push(...collectNodesWithAncestor(child, next));
    }
  }
  return out;
}

test("createHomeScreen activates only the clamped railIndex when activePane is rail", () => {
  const baseFocus = createFocusState({
    routeStack: [{ screen: "Home" }],
    activePane: "rail",
    railIndex: 0,
    detailIndex: 0,
    sections: [
      { id: "featured", items: SAMPLE_MEDIA.map((m) => m.id) },
      { id: "drama", items: ["m1", "m3"] },
      { id: "sci-fi", items: ["m2"] },
    ],
  });

  for (const railIndex of [-1, 0, 1, 2, 10]) {
    const focus = { ...baseFocus, railIndex };
    const screen = createHomeScreen({ items: SAMPLE_MEDIA, focus });
    const expected = clampIndex(railIndex, screen.rails.length);
    const activeIndices = screen.rails
      .map((rail, idx) => (rail.active ? idx : -1))
      .filter((idx) => idx >= 0);

    assert.deepEqual(
      activeIndices,
      [expected],
      `Expected only rail[${expected}] active for railIndex=${railIndex}, got ${JSON.stringify(activeIndices)}`,
    );
  }
});

test("createHomeScreen marks zero rails active when activePane is detail", () => {
  const focus = createFocusState({
    routeStack: [{ screen: "Home" }],
    activePane: "detail",
    railIndex: 0,
    detailIndex: 0,
    sections: [{ id: "featured", items: SAMPLE_MEDIA.map((m) => m.id) }],
  });
  const screen = createHomeScreen({ items: SAMPLE_MEDIA, focus });
  assert.ok(
    screen.rails.every((rail) => !rail.active),
    "No rail should be active when activePane is detail",
  );
});

test("renderScreenToHostElement emits card shadow/focus-ring outside clip elements", () => {
  const screens = [
    createHomeScreen({
      items: SAMPLE_MEDIA,
      focus: createFocusState({
        routeStack: [{ screen: "Home" }],
        activePane: "rail",
        railIndex: 0,
        detailIndex: 0,
        sections: [{ id: "featured", items: SAMPLE_MEDIA.map((m) => m.id) }],
      }),
    }),
    createSearchScreen({
      items: SAMPLE_MEDIA,
      query: "a",
      focus: createFocusState({
        routeStack: [{ screen: "Search" }],
        activePane: "detail",
        railIndex: 0,
        detailIndex: 0,
        sections: [{ id: "results", items: SAMPLE_MEDIA.map((m) => m.id) }],
      }),
    }),
    createSettingsScreen({
      sections: [
        { id: "audio", label: "Audio", items: ["output", "volume"] },
        { id: "display", label: "Display", items: ["resolution", "overscan"] },
      ],
      focus: createFocusState({
        routeStack: [{ screen: "Settings" }],
        activePane: "rail",
        railIndex: 0,
        detailIndex: 0,
        sections: [{ id: "audio", items: ["output", "volume"] }],
      }),
    }),
  ];

  const host = createHostRoot(VIEWPORT);
  for (const screen of screens) {
    const tree = renderScreenToHostElement(screen, VIEWPORT);
    const entries = collectNodesWithAncestor(tree);
    const shadows = entries.filter((e) => e.node.type === "shadow");
    assert.ok(shadows.length > 0, `${screen.screen} should emit card shadow elements`);
    for (const { ancestorTypes } of shadows) {
      assert.ok(
        !ancestorTypes.includes("clip"),
        `${screen.screen} must emit shadow outside clip elements, got ancestors: ${ancestorTypes.join(" > ")}`,
      );
    }

    const clips = entries.filter((e) => e.node.type === "clip");
    assert.equal(
      shadows.length,
      clips.length,
      `${screen.screen} should emit one unclipped shadow sibling per clipped card body`,
    );

    const frame = host.mount(tree);
    assert.ok(Array.isArray(frame.ops) && frame.ops.length > 0);
  }
});