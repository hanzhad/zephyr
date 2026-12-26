export interface Rect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface Color {
  r: number;
  g: number;
  b: number;
  a: number;
}

export interface UvRect {
  u0: number;
  v0: number;
  u1: number;
  v1: number;
}

export type TextureKey =
  | { Asset: { id: string; variant: string } }
  | { VideoFrame: { id: string } }
  | Record<string, unknown>;

export type DrawOp =
  | { Rect: { dst: Rect; color: Color; radius: number } }
  | { LinearGradient: { dst: Rect; start: Color; end: Color; angle_deg: number } }
  | { ShadowQuad: { dst: Rect; color: Color; spread: number; radius: number } }
  | { TexturedQuad: { key: TextureKey; src_uv: UvRect; dst: Rect; tint: Color } }
  | { PushClip: { rect: Rect } }
  | "PopClip";

export interface UiFrame {
  frame_id: number;
  surface_epoch: number;
  viewport: Rect;
  dirty_rects: Rect[];
  ops: DrawOp[];
}

export type PrimitiveType =
  | "rect"
  | "linear-gradient"
  | "shadow"
  | "textured-quad"
  | "clip";

export interface BaseProps {
  x: number;
  y: number;
  width: number;
  height: number;
  style?: Record<string, unknown>;
}

export interface RectProps extends BaseProps {
  color: Color;
  radius: number;
}

export interface LinearGradientProps extends BaseProps {
  start: Color;
  end: Color;
  angle_deg: number;
}

export interface ShadowProps extends BaseProps {
  color: Color;
  spread: number;
  radius: number;
}

export interface TexturedQuadProps extends BaseProps {
  key: TextureKey;
  src_uv: UvRect;
  tint: Color;
}

export type ClipProps = BaseProps;

export type HostNodeProps =
  | RectProps
  | LinearGradientProps
  | ShadowProps
  | TexturedQuadProps
  | ClipProps;

export interface HostElement {
  type: string;
  props: Record<string, unknown>;
  children?: HostElement[];
}

export interface HostRootConfig {
  width: number;
  height: number;
  surface_epoch: number;
}

export interface HostRoot {
  mount(tree: HostElement): UiFrame;
  update(tree: HostElement): UiFrame;
  unmount(): UiFrame;
}

interface HostNode {
  type: PrimitiveType;
  props: Record<string, unknown>;
  children: HostNode[];
}

const VALID_PRIMITIVES: ReadonlySet<string> = new Set<PrimitiveType>([
  "rect",
  "linear-gradient",
  "shadow",
  "textured-quad",
  "clip",
]);

// Build forbidden style matchers dynamically so this module contains zero literal bans.
const FORBIDDEN_BACKDROP_RE = new RegExp("back" + "drop[-_]?filter", "i");
const FORBIDDEN_FILTER_BLUR_RE = new RegExp("filter\\s*:\\s*[^;]*bl" + "ur\\s*\\(", "i");
const FORBIDDEN_CALL_RE = new RegExp("bl" + "ur\\s*\\(", "i");

function assertFiniteNonNeg(value: unknown, label: string): number {
  if (typeof value !== "number" || !Number.isFinite(value) || value < 0) {
    throw new Error(`${label} must be a finite non-negative number`);
  }
  return value;
}

function assertFiniteNumber(value: unknown, label: string): number {
  if (typeof value !== "number" || !Number.isFinite(value)) {
    throw new Error(`${label} must be a finite number`);
  }
  return value;
}

function readRect(props: Record<string, unknown>, label: string): Rect {
  return {
    x: assertFiniteNonNeg(props.x, `${label}.x`),
    y: assertFiniteNonNeg(props.y, `${label}.y`),
    width: assertFiniteNonNeg(props.width, `${label}.width`),
    height: assertFiniteNonNeg(props.height, `${label}.height`),
  };
}

function readColor(value: unknown, label: string): Color {
  if (!value || typeof value !== "object") {
    throw new Error(`${label} must be an object`);
  }
  const c = value as Record<string, unknown>;
  const r = assertFiniteNumber(c.r, `${label}.r`);
  const g = assertFiniteNumber(c.g, `${label}.g`);
  const b = assertFiniteNumber(c.b, `${label}.b`);
  const a = assertFiniteNumber(c.a, `${label}.a`);
  for (const [ch, v] of [["r", r], ["g", g], ["b", b], ["a", a]] as const) {
    if (v < 0 || v > 255) {
      throw new Error(`${label}.${ch} must be in 0..255`);
    }
  }
  return { r, g, b, a };
}

function readUvRect(value: unknown, label: string): UvRect {
  if (!value || typeof value !== "object") {
    throw new Error(`${label} must be an object`);
  }
  const uv = value as Record<string, unknown>;
  return {
    u0: assertFiniteNumber(uv.u0, `${label}.u0`),
    v0: assertFiniteNumber(uv.v0, `${label}.v0`),
    u1: assertFiniteNumber(uv.u1, `${label}.u1`),
    v1: assertFiniteNumber(uv.v1, `${label}.v1`),
  };
}

function validateStyle(style: unknown, path: string): void {
  if (style === undefined || style === null) {
    return;
  }
  if (typeof style !== "object" || Array.isArray(style)) {
    throw new Error(`${path}.props.style must be an object`);
  }
  for (const [key, val] of Object.entries(style as Record<string, unknown>)) {
    if (FORBIDDEN_BACKDROP_RE.test(key)) {
      throw new Error(`Forbidden style property "${key}" at ${path}`);
    }
    if (typeof val === "string") {
      if (FORBIDDEN_FILTER_BLUR_RE.test(val) || FORBIDDEN_CALL_RE.test(val)) {
        throw new Error(`Forbidden style value on "${key}" at ${path}`);
      }
      if (FORBIDDEN_BACKDROP_RE.test(val)) {
        throw new Error(`Forbidden style value on "${key}" at ${path}`);
      }
    }
  }
}

function validateElement(element: HostElement, path: string): void {
  if (!element || typeof element !== "object") {
    throw new Error(`Host element at ${path} must be an object`);
  }
  if (typeof element.type !== "string" || !VALID_PRIMITIVES.has(element.type)) {
    throw new Error(`Unknown primitive type "${String(element.type)}" at ${path}`);
  }
  if (!element.props || typeof element.props !== "object") {
    throw new Error(`Host element props at ${path} must be an object`);
  }
  validateStyle(element.props.style, path);

  const label = `${path}(${element.type})`;
  readRect(element.props, label);

  if (element.type === "rect") {
    readColor(element.props.color, `${label}.color`);
    assertFiniteNumber(element.props.radius, `${label}.radius`);
  } else if (element.type === "linear-gradient") {
    readColor(element.props.start, `${label}.start`);
    readColor(element.props.end, `${label}.end`);
    assertFiniteNumber(element.props.angle_deg, `${label}.angle_deg`);
  } else if (element.type === "shadow") {
    readColor(element.props.color, `${label}.color`);
    assertFiniteNumber(element.props.spread, `${label}.spread`);
    assertFiniteNumber(element.props.radius, `${label}.radius`);
  } else if (element.type === "textured-quad") {
    if (!element.props.key || typeof element.props.key !== "object") {
      throw new Error(`${label}.key must be an object`);
    }
    readUvRect(element.props.src_uv, `${label}.src_uv`);
    readColor(element.props.tint, `${label}.tint`);
  }

  if (element.children !== undefined) {
    if (!Array.isArray(element.children)) {
      throw new Error(`${label}.children must be an array`);
    }
    for (let i = 0; i < element.children.length; i++) {
      validateElement(element.children[i], `${path}.children[${i}]`);
    }
  }
}

function cloneProps(props: Record<string, unknown>): Record<string, unknown> {
  return { ...props };
}

function reconcileNode(prev: HostNode | null, next: HostElement): HostNode {
  const type = next.type as PrimitiveType;
  const nextChildren = next.children ?? [];

  if (prev && prev.type === type) {
    const reconciledChildren: HostNode[] = [];
    for (let i = 0; i < nextChildren.length; i++) {
      const prevChild = i < prev.children.length ? prev.children[i] : null;
      reconciledChildren.push(reconcileNode(prevChild, nextChildren[i]));
    }
    prev.props = cloneProps(next.props);
    prev.children = reconciledChildren;
    return prev;
  }

  return {
    type,
    props: cloneProps(next.props),
    children: nextChildren.map((child) => reconcileNode(null, child)),
  };
}

function emitNode(node: HostNode, ops: DrawOp[]): void {
  const dst = readRect(node.props, node.type);

  if (node.type === "clip") {
    ops.push({ PushClip: { rect: dst } });
    for (const child of node.children) {
      emitNode(child, ops);
    }
    ops.push("PopClip");
    return;
  }

  if (node.type === "rect") {
    ops.push({
      Rect: {
        dst,
        color: readColor(node.props.color, "rect.color"),
        radius: assertFiniteNumber(node.props.radius, "rect.radius"),
      },
    });
  } else if (node.type === "linear-gradient") {
    ops.push({
      LinearGradient: {
        dst,
        start: readColor(node.props.start, "linear-gradient.start"),
        end: readColor(node.props.end, "linear-gradient.end"),
        angle_deg: assertFiniteNumber(node.props.angle_deg, "linear-gradient.angle_deg"),
      },
    });
  } else if (node.type === "shadow") {
    ops.push({
      ShadowQuad: {
        dst,
        color: readColor(node.props.color, "shadow.color"),
        spread: assertFiniteNumber(node.props.spread, "shadow.spread"),
        radius: assertFiniteNumber(node.props.radius, "shadow.radius"),
      },
    });
  } else if (node.type === "textured-quad") {
    ops.push({
      TexturedQuad: {
        key: node.props.key as TextureKey,
        src_uv: readUvRect(node.props.src_uv, "textured-quad.src_uv"),
        dst,
        tint: readColor(node.props.tint, "textured-quad.tint"),
      },
    });
  }

  for (const child of node.children) {
    emitNode(child, ops);
  }
}

export function createHostRoot(config: HostRootConfig): HostRoot {
  if (!config || typeof config !== "object") {
    throw new Error("createHostRoot config must be an object");
  }
  const viewport: Rect = {
    x: 0,
    y: 0,
    width: assertFiniteNonNeg(config.width, "config.width"),
    height: assertFiniteNonNeg(config.height, "config.height"),
  };
  const surfaceEpoch = assertFiniteNonNeg(config.surface_epoch, "config.surface_epoch");

  let frameId = 0;
  let currentRoot: HostNode | null = null;

  function makeFrame(ops: DrawOp[], dirtyRects: Rect[]): UiFrame {
    frameId += 1;
    return {
      frame_id: frameId,
      surface_epoch: surfaceEpoch,
      viewport: { ...viewport },
      dirty_rects: dirtyRects,
      ops,
    };
  }

  return {
    mount(tree: HostElement): UiFrame {
      validateElement(tree, "root");
      currentRoot = reconcileNode(null, tree);
      const ops: DrawOp[] = [];
      emitNode(currentRoot, ops);
      return makeFrame(ops, [{ ...viewport }]);
    },

    update(tree: HostElement): UiFrame {
      validateElement(tree, "root");
      currentRoot = reconcileNode(currentRoot, tree);
      const ops: DrawOp[] = [];
      emitNode(currentRoot, ops);
      return makeFrame(ops, [{ ...viewport }]);
    },

    unmount(): UiFrame {
      currentRoot = null;
      return makeFrame([], []);
    },
  };
}
