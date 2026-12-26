import test from "node:test";
import assert from "node:assert/strict";

import { createFocusState } from "../../ui-focus/src/index.ts";
import {
  createHomeScreen,
  submitFrameWithContextReset,
} from "../src/index.ts";

const SAMPLE_MEDIA = [
  {
    id: "movie-1",
    title: "Dune",
    poster_id: "poster-1",
    progress_percent: 25,
  },
];

test("submitFrameWithContextReset throws on non-ContextReset GlyphAtlas uploadTexture failure without calling submitUiFrame", () => {
  const focus = createFocusState({ routeStack: [{ screen: "Home" }] });
  const screen = createHomeScreen({ items: SAMPLE_MEDIA, focus });
  const fontAtlasPages = [
    { index: 0, width: 512, height: 512, pixels: new Uint8Array(512 * 512) },
  ];
  let submitCalls = 0;

  assert.throws(
    () =>
      submitFrameWithContextReset({
        screen,
        viewport: { width: 1920, height: 1080, surface_epoch: 10 },
        fontAtlasPages,
        readAssetPixel: () => ({ width: 4, height: 4, pixels: new Uint8Array(64) }),
        uploadTexture: () => ({ ok: false, error: "OutOfMemory" }),
        submitUiFrame: () => {
          submitCalls += 1;
          return { ok: true };
        },
      }),
    /OutOfMemory/,
  );

  assert.equal(submitCalls, 0);
});

test("submitFrameWithContextReset throws on non-ContextReset Asset uploadTexture failure without calling submitUiFrame", () => {
  const focus = createFocusState({ routeStack: [{ screen: "Home" }] });
  const screen = createHomeScreen({ items: SAMPLE_MEDIA, focus });
  const fontAtlasPages = [
    { index: 0, width: 512, height: 512, pixels: new Uint8Array(512 * 512) },
  ];
  let submitCalls = 0;

  assert.throws(
    () =>
      submitFrameWithContextReset({
        screen,
        viewport: { width: 1920, height: 1080, surface_epoch: 10 },
        fontAtlasPages,
        readAssetPixel: () => ({ width: 4, height: 4, pixels: new Uint8Array(64) }),
        uploadTexture: (_epoch, key) => {
          if (key && "Asset" in key) {
            return { ok: false, error: "OutOfMemory" };
          }
          return { ok: true };
        },
        submitUiFrame: () => {
          submitCalls += 1;
          return { ok: true };
        },
      }),
    /OutOfMemory/,
  );

  assert.equal(submitCalls, 0);
});
