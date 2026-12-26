import test from "node:test";
import assert from "node:assert/strict";

import { createHostRoot } from "../src/index.ts";

const MAX_U32 = 0xffffffff;

function makeTexturedQuad(key) {
  return {
    type: "textured-quad",
    props: {
      key,
      src_uv: { u0: 0, v0: 0, u1: 1, v1: 1 },
      x: 10,
      y: 20,
      width: 100,
      height: 200,
      tint: { r: 255, g: 255, b: 255, a: 255 },
    },
  };
}

function makeRect(overrides = {}) {
  return {
    type: "rect",
    props: {
      x: 0,
      y: 0,
      width: 100,
      height: 100,
      color: { r: 10, g: 20, b: 30, a: 255 },
      radius: 0,
      ...overrides,
    },
  };
}

test("accepts valid canonical TextureKey variants including GlyphAtlas", () => {
  const root = createHostRoot({ width: 1920, height: 1080, surface_epoch: 0 });

  for (const variant of ["Thumb", "Poster", "Backdrop", "Logo"]) {
    const key = { Asset: { id: "asset-1", variant } };
    const frame = root.mount(makeTexturedQuad(key));
    assert.deepEqual(frame.ops[0].TexturedQuad.key, key);
  }

  for (const atlasId of [0, 1, MAX_U32]) {
    const key = { GlyphAtlas: atlasId };
    const frame = root.update(makeTexturedQuad(key));
    assert.deepEqual(frame.ops[0].TexturedQuad.key, key);
  }
});

test("rejects drifted and invalid TextureKey values", () => {
  const root = createHostRoot({ width: 1920, height: 1080, surface_epoch: 1 });
  const invalidKeys = [
    null,
    undefined,
    "poster",
    [],
    {},
    { VideoFrame: { id: "vf-1" } },
    { Unknown: 1 },
    { Asset: { id: "a", variant: "Poster" }, GlyphAtlas: 1 },
    { Asset: null },
    { Asset: { id: "a", variant: "Banner" } },
    { Asset: { id: "", variant: "Poster" } },
    { Asset: { id: 123, variant: "Poster" } },
    { Asset: { id: "a", variant: "Poster", extra: true } },
    { GlyphAtlas: -1 },
    { GlyphAtlas: 1.5 },
    { GlyphAtlas: MAX_U32 + 1 },
    { GlyphAtlas: "1" },
    { GlyphAtlas: Number.NaN },
    { GlyphAtlas: Number.POSITIVE_INFINITY },
  ];

  for (const badKey of invalidKeys) {
    assert.throws(
      () => root.mount(makeTexturedQuad(badKey)),
      Error,
      `expected mount to reject TextureKey ${JSON.stringify(badKey)}`,
    );
  }
});

test("enforces u32 integer bounds on RectU32 fields and HostRootConfig dimensions", () => {
  const badU32Values = [-1, 0.5, 10.25, MAX_U32 + 1, Number.NaN, Number.POSITIVE_INFINITY];

  for (const bad of badU32Values) {
    assert.throws(() => createHostRoot({ width: bad, height: 1080, surface_epoch: 0 }), Error);
    assert.throws(() => createHostRoot({ width: 1920, height: bad, surface_epoch: 0 }), Error);

    const root = createHostRoot({ width: 1920, height: 1080, surface_epoch: 0 });
    for (const field of ["x", "y", "width", "height"]) {
      assert.throws(
        () => root.mount(makeRect({ [field]: bad })),
        Error,
        `expected mount to reject ${field}=${String(bad)}`,
      );
    }
  }

  const root = createHostRoot({ width: MAX_U32, height: 0, surface_epoch: 0 });
  const frame = root.mount(makeRect({ x: 0, y: MAX_U32, width: MAX_U32, height: 0 }));
  assert.deepEqual(frame.ops[0].Rect.dst, { x: 0, y: MAX_U32, width: MAX_U32, height: 0 });
});

test("enforces non-negative integer surface_epoch", () => {
  for (const bad of [-1, 0.1, 2.5, Number.NaN, Number.POSITIVE_INFINITY]) {
    assert.throws(
      () => createHostRoot({ width: 1920, height: 1080, surface_epoch: bad }),
      Error,
      `expected createHostRoot to reject surface_epoch=${String(bad)}`,
    );
  }
});

test("enforces u8 integer bounds on ColorRgba channels", () => {
  const root = createHostRoot({ width: 1920, height: 1080, surface_epoch: 1 });
  const badChannels = [-1, 0.5, 127.1, 255.5, 256, Number.NaN, Number.POSITIVE_INFINITY];

  for (const ch of ["r", "g", "b", "a"]) {
    for (const bad of badChannels) {
      const color = { r: 0, g: 0, b: 0, a: 255, [ch]: bad };
      assert.throws(
        () => root.mount(makeRect({ color })),
        Error,
        `expected mount to reject color.${ch}=${String(bad)}`,
      );
    }
  }

  const ok = root.mount(makeRect({ color: { r: 0, g: 128, b: 255, a: 0 } }));
  assert.deepEqual(ok.ops[0].Rect.color, { r: 0, g: 128, b: 255, a: 0 });
});
