import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { createHostRoot } from "../src/index.ts";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const PKG_ROOT = path.resolve(__dirname, "..");
const SRC_DIR = path.join(PKG_ROOT, "src");

// Build forbidden style tokens dynamically so this test file contains zero literal bans.
const PROP_BACKDROP_KEBAB = "back" + "drop-filter";
const PROP_BACKDROP_CAMEL = "back" + "dropFilter";
const PROP_FILTER_BLUR_VAL = "bl" + "ur(8px)";
const PROP_NESTED_BLUR_VAL = "saturate(1.2) " + "bl" + "ur(4px)";
const FORBIDDEN_PREFIX = "zeph" + "yr-";
const FORBIDDEN_BACKDROP_RE = new RegExp("back" + "drop[-_]?filter", "i");
const FORBIDDEN_FILTER_BLUR_RE = new RegExp("filter\\s*:\\s*[^;]*bl" + "ur\\s*\\(", "i");
const FORBIDDEN_BLUR_CALL_RE = new RegExp("bl" + "ur\\s*\\(", "i");

const VALID_DRAW_OP_TAGS = new Set([
  "Rect",
  "LinearGradient",
  "ShadowQuad",
  "TexturedQuad",
  "PushClip",
]);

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

function assertValidRect(rect, label = "rect") {
  assert.ok(rect && typeof rect === "object", `${label} must be an object`);
  for (const key of ["x", "y", "width", "height"]) {
    assert.equal(typeof rect[key], "number", `${label}.${key} must be a number`);
    assert.ok(Number.isFinite(rect[key]), `${label}.${key} must be finite`);
    assert.ok(rect[key] >= 0, `${label}.${key} must be non-negative`);
  }
}

function assertValidColor(color, label = "color") {
  assert.ok(color && typeof color === "object", `${label} must be an object`);
  for (const ch of ["r", "g", "b", "a"]) {
    assert.equal(typeof color[ch], "number", `${label}.${ch} must be a number`);
    assert.ok(color[ch] >= 0 && color[ch] <= 255, `${label}.${ch} must be in 0..255`);
  }
}

function assertValidDrawOp(op, index) {
  if (op === "PopClip") return;
  assert.ok(op && typeof op === "object", `ops[${index}] must be an object or "PopClip"`);
  const keys = Object.keys(op);
  assert.equal(keys.length, 1, `ops[${index}] must be a single externally-tagged DrawOp`);
  const tag = keys[0];
  assert.ok(VALID_DRAW_OP_TAGS.has(tag), `ops[${index}] has unknown DrawOp tag "${tag}"`);
  const payload = op[tag];
  if (tag === "Rect") {
    assertValidRect(payload.dst, `ops[${index}].Rect.dst`);
    assertValidColor(payload.color, `ops[${index}].Rect.color`);
    assert.equal(typeof payload.radius, "number", `ops[${index}].Rect.radius must be a number`);
  } else if (tag === "LinearGradient") {
    assertValidRect(payload.dst, `ops[${index}].LinearGradient.dst`);
    assertValidColor(payload.start, `ops[${index}].LinearGradient.start`);
    assertValidColor(payload.end, `ops[${index}].LinearGradient.end`);
    assert.equal(typeof payload.angle_deg, "number", `ops[${index}].LinearGradient.angle_deg must be a number`);
  } else if (tag === "ShadowQuad") {
    assertValidRect(payload.dst, `ops[${index}].ShadowQuad.dst`);
    assertValidColor(payload.color, `ops[${index}].ShadowQuad.color`);
    assert.equal(typeof payload.spread, "number", `ops[${index}].ShadowQuad.spread must be a number`);
    assert.equal(typeof payload.radius, "number", `ops[${index}].ShadowQuad.radius must be a number`);
  } else if (tag === "TexturedQuad") {
    assertValidRect(payload.dst, `ops[${index}].TexturedQuad.dst`);
    assertValidColor(payload.tint, `ops[${index}].TexturedQuad.tint`);
    assert.ok(payload.key && typeof payload.key === "object", `ops[${index}].TexturedQuad.key must be an object`);
    assert.ok(payload.src_uv && typeof payload.src_uv === "object", `ops[${index}].TexturedQuad.src_uv must be an object`);
  } else if (tag === "PushClip") {
    assertValidRect(payload.rect, `ops[${index}].PushClip.rect`);
  }
}

function assertValidUiFrame(frame, expectedViewport) {
  assert.ok(frame && typeof frame === "object", "frame must be an object");
  assert.equal(typeof frame.frame_id, "number", "frame.frame_id must be a number");
  assert.equal(typeof frame.surface_epoch, "number", "frame.surface_epoch must be a number");
  assertValidRect(frame.viewport, "frame.viewport");
  if (expectedViewport) {
    assert.deepEqual(frame.viewport, expectedViewport);
  }
  assert.ok(Array.isArray(frame.dirty_rects), "frame.dirty_rects must be an array");
  for (let i = 0; i < frame.dirty_rects.length; i++) {
    assertValidRect(frame.dirty_rects[i], `frame.dirty_rects[${i}]`);
  }
  assert.ok(Array.isArray(frame.ops), "frame.ops must be an array");
  let clipDepth = 0;
  for (let i = 0; i < frame.ops.length; i++) {
    const op = frame.ops[i];
    assertValidDrawOp(op, i);
    if (op && typeof op === "object" && "PushClip" in op) clipDepth++;
    if (op === "PopClip") {
      clipDepth--;
      assert.ok(clipDepth >= 0, `Unmatched PopClip at ops[${i}]`);
    }
  }
  assert.equal(clipDepth, 0, "PushClip / PopClip ops must be balanced");
}

function makeSampleTree(accentColor = { r: 30, g: 120, b: 240, a: 255 }) {
  return {
    type: "rect",
    props: {
      x: 0,
      y: 0,
      width: 1920,
      height: 1080,
      color: { r: 12, g: 14, b: 18, a: 255 },
      radius: 0,
    },
    children: [
      {
        type: "linear-gradient",
        props: {
          x: 0,
          y: 0,
          width: 1920,
          height: 320,
          start: accentColor,
          end: { r: 12, g: 14, b: 18, a: 0 },
          angle_deg: 180,
        },
      },
      {
        type: "shadow",
        props: {
          x: 40,
          y: 40,
          width: 300,
          height: 420,
          color: { r: 0, g: 0, b: 0, a: 128 },
          spread: 4,
          radius: 12,
        },
      },
      {
        type: "clip",
        props: { x: 40, y: 40, width: 300, height: 420 },
        children: [
          {
            type: "textured-quad",
            props: {
              key: { Asset: { id: "poster-001", variant: "Poster" } },
              src_uv: { u0: 0, v0: 0, u1: 1, v1: 1 },
              x: 40,
              y: 40,
              width: 300,
              height: 420,
              tint: { r: 255, g: 255, b: 255, a: 255 },
            },
          },
        ],
      },
    ],
  };
}

test("createHostRoot exposes mount, update, and unmount lifecycle methods", () => {
  const root = createHostRoot({ width: 1920, height: 1080, surface_epoch: 3 });
  assert.ok(root && typeof root === "object", "createHostRoot must return an object");
  assert.equal(typeof root.mount, "function", "root.mount must be a function");
  assert.equal(typeof root.update, "function", "root.update must be a function");
  assert.equal(typeof root.unmount, "function", "root.unmount must be a function");
});

test("mount emits a valid UiFrame with balanced clip and DrawOp entries", () => {
  const root = createHostRoot({ width: 1920, height: 1080, surface_epoch: 3 });
  const frame = root.mount(makeSampleTree());

  assertValidUiFrame(frame, { x: 0, y: 0, width: 1920, height: 1080 });
  assert.equal(frame.surface_epoch, 3);
  assert.ok(frame.ops.length >= 5, "expected mounted frame to contain all primitive ops and clips");

  const hasRect = frame.ops.some((op) => op && typeof op === "object" && "Rect" in op);
  const hasGradient = frame.ops.some((op) => op && typeof op === "object" && "LinearGradient" in op);
  const hasShadow = frame.ops.some((op) => op && typeof op === "object" && "ShadowQuad" in op);
  const hasPushClip = frame.ops.some((op) => op && typeof op === "object" && "PushClip" in op);
  const hasPopClip = frame.ops.some((op) => op === "PopClip");
  const hasTexture = frame.ops.some((op) => op && typeof op === "object" && "TexturedQuad" in op);

  assert.ok(hasRect, "expected Rect op");
  assert.ok(hasGradient, "expected LinearGradient op");
  assert.ok(hasShadow, "expected ShadowQuad op");
  assert.ok(hasPushClip && hasPopClip, "expected PushClip and PopClip ops");
  assert.ok(hasTexture, "expected TexturedQuad op");
});

test("update reconciles tree changes and increments frame_id", () => {
  const root = createHostRoot({ width: 1920, height: 1080, surface_epoch: 2 });
  const mounted = root.mount(makeSampleTree({ r: 30, g: 120, b: 240, a: 255 }));
  assertValidUiFrame(mounted, { x: 0, y: 0, width: 1920, height: 1080 });

  const nextColor = { r: 220, g: 60, b: 40, a: 255 };
  const updatedTree = makeSampleTree(nextColor);
  updatedTree.children.push({
    type: "rect",
    props: { x: 500, y: 200, width: 120, height: 60, color: nextColor, radius: 8 },
  });

  const updated = root.update(updatedTree);
  assertValidUiFrame(updated, { x: 0, y: 0, width: 1920, height: 1080 });
  assert.ok(
    updated.frame_id > mounted.frame_id,
    `expected frame_id to advance (${mounted.frame_id} -> ${updated.frame_id})`,
  );
  assert.equal(updated.surface_epoch, 2);
  assert.equal(updated.ops.length, mounted.ops.length + 1);

  const gradOp = updated.ops.find((op) => op && typeof op === "object" && "LinearGradient" in op);
  assert.deepEqual(gradOp.LinearGradient.start, nextColor);
});

test("unmount clears the tree and emits an empty ops frame idempotently", () => {
  const root = createHostRoot({ width: 1920, height: 1080, surface_epoch: 1 });
  const mounted = root.mount(makeSampleTree());
  assert.ok(mounted.ops.length > 0);

  const unmounted = root.unmount();
  assertValidUiFrame(unmounted, { x: 0, y: 0, width: 1920, height: 1080 });
  assert.deepEqual(unmounted.ops, []);

  const second = root.unmount();
  assertValidUiFrame(second, { x: 0, y: 0, width: 1920, height: 1080 });
  assert.deepEqual(second.ops, []);
});

test("mount and update reject forbidden blur styles at any tree depth", () => {
  const badStyles = [
    { [PROP_BACKDROP_KEBAB]: PROP_FILTER_BLUR_VAL },
    { [PROP_BACKDROP_CAMEL]: PROP_FILTER_BLUR_VAL },
    { filter: PROP_FILTER_BLUR_VAL },
    { filter: PROP_NESTED_BLUR_VAL },
  ];

  for (const style of badStyles) {
    const root = createHostRoot({ width: 1920, height: 1080, surface_epoch: 1 });
    assert.throws(
      () =>
        root.mount({
          type: "rect",
          props: {
            x: 0,
            y: 0,
            width: 100,
            height: 100,
            color: { r: 0, g: 0, b: 0, a: 255 },
            radius: 0,
            style,
          },
        }),
      Error,
      `expected mount to reject style ${JSON.stringify(style)}`,
    );

    root.mount({
      type: "rect",
      props: {
        x: 0,
        y: 0,
        width: 100,
        height: 100,
        color: { r: 0, g: 0, b: 0, a: 255 },
        radius: 0,
      },
    });
    assert.throws(
      () =>
        root.update({
          type: "clip",
          props: { x: 0, y: 0, width: 100, height: 100 },
          children: [
            {
              type: "rect",
              props: {
                x: 0,
                y: 0,
                width: 50,
                height: 50,
                color: { r: 255, g: 255, b: 255, a: 255 },
                radius: 4,
                style,
              },
            },
          ],
        }),
      Error,
      `expected update to reject nested style ${JSON.stringify(style)}`,
    );
  }
});

test("mount and update reject unknown primitive types", () => {
  const root = createHostRoot({ width: 1920, height: 1080, surface_epoch: 1 });
  for (const badType of ["div", "canvas", "svg", "unknown-widget"]) {
    assert.throws(
      () => root.mount({ type: badType, props: {} }),
      Error,
      `expected mount to reject unknown primitive "${badType}"`,
    );
  }

  root.mount({
    type: "rect",
    props: {
      x: 0,
      y: 0,
      width: 100,
      height: 100,
      color: { r: 0, g: 0, b: 0, a: 255 },
      radius: 0,
    },
  });
  assert.throws(
    () =>
      root.update({
        type: "clip",
        props: { x: 0, y: 0, width: 100, height: 100 },
        children: [{ type: "div", props: {} }],
      }),
    Error,
    "expected update to reject unknown nested primitive",
  );
});

test("ui-react-host source contains zero banned blur styles, zero react-dom, and zero legacy prefix", () => {
  const scanTargets = [
    path.join(PKG_ROOT, "package.json"),
    ...listFilesRecursive(SRC_DIR),
  ].filter((f) => fs.existsSync(f));

  assert.ok(scanTargets.length > 0, "expected files to scan in ui-react-host");

  for (const file of scanTargets) {
    const text = fs.readFileSync(file, "utf8");
    const rel = path.relative(PKG_ROOT, file);
    assert.ok(!text.includes(FORBIDDEN_PREFIX), `Forbidden legacy prefix in ${rel}`);
    assert.ok(!FORBIDDEN_BACKDROP_RE.test(text), `Forbidden backdrop style in ${rel}`);
    assert.ok(!FORBIDDEN_FILTER_BLUR_RE.test(text), `Forbidden filter blur style in ${rel}`);
    assert.ok(!FORBIDDEN_BLUR_CALL_RE.test(text), `Forbidden blur call in ${rel}`);
    assert.ok(!text.includes("react-dom"), `Forbidden react-dom reference in ${rel}`);
  }
});
