import test from "node:test";
import assert from "node:assert/strict";

import { renderFrameToRgba } from "../src/index.ts";

function pixelAt(buf, x, y, width) {
  const off = (y * width + x) * 4;
  return [buf[off], buf[off + 1], buf[off + 2], buf[off + 3]];
}

function makeFrame(ops, width, height) {
  return {
    frame_id: 1,
    surface_epoch: 1,
    viewport: { x: 0, y: 0, width, height },
    dirty_rects: [],
    ops,
  };
}

test("TexturedQuad samples Alpha8 glyph mask modulating tint.a with Porter-Duff SRC_OVER", () => {
  const width = 4;
  const height = 2;
  // 2x2 Alpha8 glyph mask:
  // row 0: [0, 255]
  // row 1: [128, 255]
  const glyphPixels = new Uint8Array([0, 255, 128, 255]);
  const textures = new Map([
    [
      7,
      {
        width: 2,
        height: 2,
        format: "Alpha8",
        pixels: glyphPixels,
      },
    ],
  ]);

  const frame = makeFrame(
    [
      {
        Rect: {
          dst: { x: 0, y: 0, width, height },
          color: { r: 20, g: 40, b: 60, a: 255 },
          radius: 0,
        },
      },
      {
        TexturedQuad: {
          key: { GlyphAtlas: 7 },
          src_uv: { u0: 0, v0: 0, u1: 1, v1: 1 },
          dst: { x: 1, y: 0, width: 2, height: 2 },
          tint: { r: 200, g: 100, b: 50, a: 200 },
        },
      },
    ],
    width,
    height,
  );

  const rgba = renderFrameToRgba(frame, width, height, textures);

  // Outside quad remains background.
  assert.deepEqual(pixelAt(rgba, 0, 0, width), [20, 40, 60, 255]);
  // Alpha8=0 -> modulated alpha=0 -> background untouched.
  assert.deepEqual(pixelAt(rgba, 1, 0, width), [20, 40, 60, 255]);
  // Alpha8=255 -> modulated alpha = floor((200*255+127)/255) = 200.
  // SRC_OVER over [20, 40, 60, 255]:
  const saFull = 200 / 255;
  assert.deepEqual(pixelAt(rgba, 2, 0, width), [
    Math.round(200 * saFull + 20 * (1 - saFull)),
    Math.round(100 * saFull + 40 * (1 - saFull)),
    Math.round(50 * saFull + 60 * (1 - saFull)),
    255,
  ]);
  // Alpha8=128 -> modulated alpha = floor((200*128+127)/255) = 100.
  const saHalf = 100 / 255;
  assert.deepEqual(pixelAt(rgba, 1, 1, width), [
    Math.round(200 * saHalf + 20 * (1 - saHalf)),
    Math.round(100 * saHalf + 40 * (1 - saHalf)),
    Math.round(50 * saHalf + 60 * (1 - saHalf)),
    255,
  ]);
});

test("TexturedQuad samples Rgba8 texture via src_uv sub-region and applies tint", () => {
  const width = 4;
  const height = 4;
  // 2x2 Rgba8 texture:
  // (0,0) = red,   (1,0) = green
  // (0,1) = blue,  (1,1) = white
  const texPixels = new Uint8Array([
    255, 0, 0, 255,   0, 255, 0, 255,
    0, 0, 255, 255,   255, 255, 255, 255,
  ]);
  const textures = new Map([
    [
      "Asset:poster-1:Poster",
      {
        width: 2,
        height: 2,
        format: "Rgba8",
        pixels: texPixels,
      },
    ],
  ]);

  const frame = makeFrame(
    [
      {
        TexturedQuad: {
          key: { Asset: { id: "poster-1", variant: "Poster" } },
          // Sample only the bottom-right texel (white).
          src_uv: { u0: 0.5, v0: 0.5, u1: 1.0, v1: 1.0 },
          dst: { x: 1, y: 1, width: 2, height: 2 },
          tint: { r: 128, g: 255, b: 64, a: 255 },
        },
      },
    ],
    width,
    height,
  );

  const rgba = renderFrameToRgba(frame, width, height, textures);
  assert.deepEqual(pixelAt(rgba, 0, 0, width), [0, 0, 0, 0]);
  assert.deepEqual(pixelAt(rgba, 1, 1, width), [128, 255, 64, 255]);
  assert.deepEqual(pixelAt(rgba, 2, 2, width), [128, 255, 64, 255]);

  // Now sample top-left (red) with half green tint -> stays tinted red (200, 0, 0, 255).
  const frameRed = makeFrame(
    [
      {
        TexturedQuad: {
          key: { Asset: { id: "poster-1", variant: "Poster" } },
          src_uv: { u0: 0.0, v0: 0.0, u1: 0.5, v1: 0.5 },
          dst: { x: 0, y: 0, width: 2, height: 2 },
          tint: { r: 200, g: 128, b: 255, a: 255 },
        },
      },
    ],
    width,
    height,
  );
  const rgbaRed = renderFrameToRgba(frameRed, width, height, textures);
  assert.deepEqual(pixelAt(rgbaRed, 0, 0, width), [200, 0, 0, 255]);
  assert.deepEqual(pixelAt(rgbaRed, 1, 1, width), [200, 0, 0, 255]);
});

test("TexturedQuad falls back to solid tint rect only when texture is missing", () => {
  const width = 4;
  const height = 4;
  const textures = new Map();

  const frame = makeFrame(
    [
      {
        TexturedQuad: {
          key: { GlyphAtlas: 99 },
          src_uv: { u0: 0, v0: 0, u1: 1, v1: 1 },
          dst: { x: 1, y: 1, width: 2, height: 2 },
          tint: { r: 10, g: 20, b: 30, a: 255 },
        },
      },
    ],
    width,
    height,
  );

  const rgba = renderFrameToRgba(frame, width, height, textures);
  assert.deepEqual(pixelAt(rgba, 0, 0, width), [0, 0, 0, 0]);
  assert.deepEqual(pixelAt(rgba, 1, 1, width), [10, 20, 30, 255]);
  assert.deepEqual(pixelAt(rgba, 2, 2, width), [10, 20, 30, 255]);
});