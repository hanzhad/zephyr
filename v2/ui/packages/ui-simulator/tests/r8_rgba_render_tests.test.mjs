import test from "node:test";
import assert from "node:assert/strict";

import {
  createFakeKernelTransport,
  createUiSimulator,
  renderFrameToRgba,
} from "../src/index.ts";

const WIDTH = 1280;
const HEIGHT = 720;
const EXPECTED_LEN = WIDTH * HEIGHT * 4;
const VIEWPORT = { width: WIDTH, height: HEIGHT, surface_epoch: 1 };

const CANONICAL_SCREENS = [
  "Home",
  "Channels",
  "Movies",
  "Detail",
  "Settings",
  "PlayerOsd",
];

function pixelAt(buf, x, y, width = WIDTH) {
  const off = (y * width + x) * 4;
  return [buf[off], buf[off + 1], buf[off + 2], buf[off + 3]];
}

function makeFrame(ops, frameId = 1, surfaceEpoch = 1, width = WIDTH, height = HEIGHT) {
  return {
    frame_id: frameId,
    surface_epoch: surfaceEpoch,
    viewport: { x: 0, y: 0, width, height },
    dirty_rects: [],
    ops,
  };
}

function buildCanonicalScreenFrame(screenName, frameId) {
  const bg = {
    Rect: {
      dst: { x: 0, y: 0, width: WIDTH, height: HEIGHT },
      color: { r: 16, g: 20, b: 28, a: 255 },
      radius: 0,
    },
  };

  const topAccent = {
    LinearGradient: {
      dst: { x: 0, y: 0, width: WIDTH, height: 96 },
      start: { r: 28, g: 38, b: 56, a: 255 },
      end: { r: 16, g: 20, b: 28, a: 255 },
      angle_deg: 90,
    },
  };

  switch (screenName) {
    case "Home":
      return makeFrame(
        [
          bg,
          topAccent,
          {
            ShadowQuad: {
              dst: { x: 48, y: 140, width: 280, height: 180 },
              color: { r: 0, g: 0, b: 0, a: 160 },
              spread: 12,
              radius: 12,
            },
          },
          {
            Rect: {
              dst: { x: 48, y: 140, width: 280, height: 180 },
              color: { r: 44, g: 122, b: 224, a: 255 },
              radius: 12,
            },
          },
          {
            Rect: {
              dst: { x: 360, y: 140, width: 280, height: 180 },
              color: { r: 52, g: 64, b: 84, a: 255 },
              radius: 12,
            },
          },
        ],
        frameId,
      );
    case "Channels":
      return makeFrame(
        [
          bg,
          topAccent,
          {
            Rect: {
              dst: { x: 48, y: 120, width: 1184, height: 76 },
              color: { r: 34, g: 52, b: 82, a: 255 },
              radius: 8,
            },
          },
          {
            Rect: {
              dst: { x: 48, y: 212, width: 1184, height: 76 },
              color: { r: 28, g: 36, b: 48, a: 255 },
              radius: 8,
            },
          },
        ],
        frameId,
      );
    case "Movies":
      return makeFrame(
        [
          bg,
          topAccent,
          {
            Rect: {
              dst: { x: 48, y: 120, width: 200, height: 300 },
              color: { r: 120, g: 64, b: 148, a: 255 },
              radius: 10,
            },
          },
          {
            Rect: {
              dst: { x: 272, y: 120, width: 200, height: 300 },
              color: { r: 56, g: 92, b: 120, a: 255 },
              radius: 10,
            },
          },
        ],
        frameId,
      );
    case "Detail":
      return makeFrame(
        [
          bg,
          topAccent,
          {
            Rect: {
              dst: { x: 64, y: 128, width: 320, height: 460 },
              color: { r: 72, g: 88, b: 116, a: 255 },
              radius: 14,
            },
          },
          {
            Rect: {
              dst: { x: 432, y: 420, width: 220, height: 56 },
              color: { r: 44, g: 156, b: 244, a: 255 },
              radius: 8,
            },
          },
        ],
        frameId,
      );
    case "Settings":
      return makeFrame(
        [
          bg,
          { PushClip: { rect: { x: 0, y: 0, width: 422, height: HEIGHT } } },
          {
            Rect: {
              dst: { x: 24, y: 100, width: 374, height: 64 },
              color: { r: 48, g: 96, b: 168, a: 255 },
              radius: 8,
            },
          },
          "PopClip",
          { PushClip: { rect: { x: 422, y: 0, width: 858, height: HEIGHT } } },
          {
            Rect: {
              dst: { x: 456, y: 100, width: 780, height: 64 },
              color: { r: 36, g: 44, b: 58, a: 255 },
              radius: 8,
            },
          },
          "PopClip",
        ],
        frameId,
      );
    case "PlayerOsd":
      return makeFrame(
        [
          {
            LinearGradient: {
              dst: { x: 0, y: 520, width: WIDTH, height: 200 },
              start: { r: 0, g: 0, b: 0, a: 0 },
              end: { r: 0, g: 0, b: 0, a: 210 },
              angle_deg: 180,
            },
          },
          {
            Rect: {
              dst: { x: 64, y: 636, width: 1152, height: 8 },
              color: { r: 255, g: 255, b: 255, a: 96 },
              radius: 4,
            },
          },
          {
            Rect: {
              dst: { x: 64, y: 636, width: 420, height: 8 },
              color: { r: 44, g: 156, b: 244, a: 255 },
              radius: 4,
            },
          },
        ],
        frameId,
      );
    default:
      throw new Error(`Unknown canonical screen: ${screenName}`);
  }
}

test("renderFrameToRgba renders 1280x720 Rect and LinearGradient into exact RGBA8 buffer", () => {
  const frame = makeFrame([
    {
      Rect: {
        dst: { x: 0, y: 0, width: WIDTH, height: HEIGHT },
        color: { r: 10, g: 20, b: 30, a: 255 },
        radius: 0,
      },
    },
    {
      Rect: {
        dst: { x: 100, y: 120, width: 200, height: 100 },
        color: { r: 220, g: 40, b: 60, a: 255 },
        radius: 0,
      },
    },
    {
      LinearGradient: {
        dst: { x: 400, y: 100, width: 400, height: 60 },
        start: { r: 0, g: 0, b: 255, a: 255 },
        end: { r: 255, g: 0, b: 0, a: 255 },
        angle_deg: 0,
      },
    },
  ]);

  const rgba = renderFrameToRgba(frame);
  assert.ok(rgba instanceof Uint8Array, "renderFrameToRgba must return a Uint8Array");
  assert.equal(rgba.byteLength, EXPECTED_LEN, "RGBA8 buffer length must be 1280 * 720 * 4");

  assert.deepEqual(pixelAt(rgba, 10, 10), [10, 20, 30, 255]);
  assert.deepEqual(pixelAt(rgba, 150, 150), [220, 40, 60, 255]);
  assert.deepEqual(pixelAt(rgba, 350, 150), [10, 20, 30, 255]);

  const gradLeft = pixelAt(rgba, 405, 130);
  const gradRight = pixelAt(rgba, 795, 130);
  assert.notDeepEqual(
    gradLeft,
    gradRight,
    "LinearGradient must vary color across its destination rect",
  );
});

test("renderFrameToRgba respects PushClip and PopClip nesting", () => {
  const frame = makeFrame([
    {
      Rect: {
        dst: { x: 0, y: 0, width: WIDTH, height: HEIGHT },
        color: { r: 0, g: 0, b: 0, a: 255 },
        radius: 0,
      },
    },
    { PushClip: { rect: { x: 100, y: 100, width: 100, height: 100 } } },
    {
      Rect: {
        dst: { x: 50, y: 50, width: 250, height: 250 },
        color: { r: 0, g: 200, b: 100, a: 255 },
        radius: 0,
      },
    },
    "PopClip",
  ]);

  const rgba = renderFrameToRgba(frame);
  assert.equal(rgba.byteLength, EXPECTED_LEN);
  assert.deepEqual(pixelAt(rgba, 150, 150), [0, 200, 100, 255]);
  assert.deepEqual(pixelAt(rgba, 75, 75), [0, 0, 0, 255]);
  assert.deepEqual(pixelAt(rgba, 250, 250), [0, 0, 0, 255]);
});

test("renderFrameToRgba covers all 6 canonical screens at 1280x720 deterministically", () => {
  assert.equal(CANONICAL_SCREENS.length, 6);

  const hashes = new Set();
  for (let i = 0; i < CANONICAL_SCREENS.length; i++) {
    const screenName = CANONICAL_SCREENS[i];
    const frame = buildCanonicalScreenFrame(screenName, i + 1);

    const first = renderFrameToRgba(frame);
    const second = renderFrameToRgba(frame);

    assert.ok(first instanceof Uint8Array, `${screenName}: must return Uint8Array`);
    assert.equal(first.byteLength, EXPECTED_LEN, `${screenName}: must be 1280x720 RGBA8`);
    assert.deepEqual(first, second, `${screenName}: rendering must be deterministic`);

    const nonZero = first.some((byte) => byte !== 0);
    assert.ok(nonZero, `${screenName}: rendered RGBA8 buffer must be non-blank`);

    if (screenName === "PlayerOsd") {
      const topRightX = Math.floor((3 * WIDTH) / 4);
      const topRightY = Math.floor(HEIGHT / 8);
      for (const op of frame.ops) {
        if (typeof op === "object" && op !== null && "TexturedQuad" in op) {
          const { dst } = op.TexturedQuad;
          const inCornerClockRegion = dst.x >= topRightX && dst.y < topRightY;
          assert.equal(
            inCornerClockRegion,
            false,
            "PlayerOsd must emit zero corner clock quads in the top-right quadrant",
          );
        }
      }
      assert.deepEqual(
        pixelAt(first, WIDTH - 24, 24),
        [0, 0, 0, 0],
        "PlayerOsd top-right corner clock region must remain transparent",
      );
    }

    hashes.add(Buffer.from(first).toString("base64"));
  }

  assert.equal(
    hashes.size,
    CANONICAL_SCREENS.length,
    "All 6 canonical screens must render distinct 1280x720 RGBA8 buffers",
  );
});

test("renderFrameToRgba renders mounted UiSimulator frames at 1280x720", () => {
  const sim = createUiSimulator({
    viewport: VIEWPORT,
    items: [
      {
        id: "m1",
        provider: "demo",
        kind: "Movie",
        title: "North Horizon",
        category: "Drama",
        poster_asset: null,
        duration_sec: 5400,
        drm_scheme: "None",
      },
    ],
    sections: [{ id: "audio", label: "Audio", items: ["output", "volume"] }],
    transport: createFakeKernelTransport(),
  });

  try {
    for (const screenName of ["Home", "Catalog", "Settings", "Player"]) {
      const result = sim.mountScreen(screenName);
      const rgba = renderFrameToRgba(result.frame);
      assert.equal(
        rgba.byteLength,
        EXPECTED_LEN,
        `${screenName}: mounted simulator frame must render to 1280x720 RGBA8`,
      );
    }
  } finally {
    sim.dispose();
  }
});

test("renderFrameToRgba rejects zero-sized viewports", () => {
  const invalidFrame = makeFrame([], 1, 1, 0, HEIGHT);
  assert.throws(
    () => renderFrameToRgba(invalidFrame),
    Error,
    "renderFrameToRgba must throw on zero-width viewport",
  );
});
