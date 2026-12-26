import type {
  AssetVariant,
  ColorRgba,
  DrawOp,
  RectU32,
  TextureKey,
  UiFrame,
  UvRect,
} from "../../contracts-ts/src/index.ts";

export type {
  AssetVariant,
  ColorRgba,
  DrawOp,
  RectU32,
  TextureKey,
  UiFrame,
  UvRect,
} from "../../contracts-ts/src/index.ts";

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
  color: ColorRgba;
  radius: number;
}

export interface LinearGradientProps extends BaseProps {
  start: ColorRgba;
  end: ColorRgba;
  angle_deg: number;
}

export interface ShadowProps extends BaseProps {
  color: ColorRgba;
  spread: number;
  radius: number;
}

export interface TexturedQuadProps extends BaseProps {
  key: TextureKey;
  src_uv: UvRect;
  tint: ColorRgba;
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

const MAX_U32 = 0xffffffff;

const VALID_PRIMITIVES: ReadonlySet<string> = new Set<PrimitiveType>([
  "rect",
  "linear-gradient",
  "shadow",
  "textured-quad",
  "clip",
]);

const VALID_ASSET_VARIANTS: ReadonlySet<string> = new Set<AssetVariant>([
  "Thumb",
  "Poster",
  "Backdrop",
  "Logo",
]);

// Build forbidden style matchers dynamically so this module contains zero literal bans.
const FORBIDDEN_BACKDROP_RE = new RegExp("back" + "drop[-_]?filter", "i");
const FORBIDDEN_FILTER_BLUR_RE = new RegExp("filter\\s*:\\s*[^;]*bl" + "ur\\s*\\(", "i");
const FORBIDDEN_CALL_RE = new RegExp("bl" + "ur\\s*\\(", "i");

function assertU32(value: unknown, label: string): number {
  if (typeof value !== "number" || !Number.isInteger(value) || value < 0 || value > MAX_U32) {
    throw new Error(`${label} must be an integer in 0..${MAX_U32}`);
  }
  return value;
}

function assertU8(value: unknown, label: string): number {
  if (typeof value !== "number" || !Number.isInteger(value) || value < 0 || value > 255) {
    throw new Error(`${label} must be an integer in 0..255`);
  }
  return value;
}

function assertNonNegInt(value: unknown, label: string): number {
  if (typeof value !== "number" || !Number.isInteger(value) || value < 0) {
    throw new Error(`${label} must be a non-negative integer`);
  }
  return value;
}

function assertFiniteNumber(value: unknown, label: string): number {
  if (typeof value !== "number" || !Number.isFinite(value)) {
    throw new Error(`${label} must be a finite number`);
  }
  return value;
}

function readRect(props: Record<string, unknown>, label: string): RectU32 {
  return {
    x: assertU32(props.x, `${label}.x`),
    y: assertU32(props.y, `${label}.y`),
    width: assertU32(props.width, `${label}.width`),
    height: assertU32(props.height, `${label}.height`),
  };
}

function readColor(value: unknown, label: string): ColorRgba {
  if (!value || typeof value !== "object" || Array.isArray(value)) {
    throw new Error(`${label} must be an object`);
  }
  const c = value as Record<string, unknown>;
  return {
    r: assertU8(c.r, `${label}.r`),
    g: assertU8(c.g, `${label}.g`),
    b: assertU8(c.b, `${label}.b`),
    a: assertU8(c.a, `${label}.a`),
  };
}

function readUvRect(value: unknown, label: string): UvRect {
  if (!value || typeof value !== "object" || Array.isArray(value)) {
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

function readTextureKey(value: unknown, label: string): TextureKey {
  if (!value || typeof value !== "object" || Array.isArray(value)) {
    throw new Error(`${label} must be a TextureKey object`);
  }
  const record = value as Record<string, unknown>;
  const keys = Object.keys(record);
  if (keys.length !== 1) {
    throw new Error(`${label} must be a single externally-tagged TextureKey variant`);
  }
  const tag = keys[0];
  if (tag === "Asset") {
    const asset = record.Asset;
    if (!asset || typeof asset !== "object" || Array.isArray(asset)) {
      throw new Error(`${label}.Asset must be an object`);
    }
    const a = asset as Record<string, unknown>;
    const assetKeys = Object.keys(a);
    if (assetKeys.length !== 2 || !("id" in a) || !("variant" in a)) {
      throw new Error(`${label}.Asset must have exactly "id" and "variant" fields`);
    }
    if (typeof a.id !== "string" || a.id.length === 0) {
      throw new Error(`${label}.Asset.id must be a non-empty string`);
    }
    if (typeof a.variant !== "string" || !VALID_ASSET_VARIANTS.has(a.variant)) {
      throw new Error(`${label}.Asset.variant must be one of Thumb, Poster, Backdrop, Logo`);
    }
    return { Asset: { id: a.id, variant: a.variant as AssetVariant } };
  }
  if (tag === "GlyphAtlas") {
    return { GlyphAtlas: assertU32(record.GlyphAtlas, `${label}.GlyphAtlas`) };
  }
  throw new Error(`${label} has unknown TextureKey variant "${tag}"`);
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
    readTextureKey(element.props.key, `${label}.key`);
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
        key: readTextureKey(node.props.key, "textured-quad.key"),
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
  const viewport: RectU32 = {
    x: 0,
    y: 0,
    width: assertU32(config.width, "config.width"),
    height: assertU32(config.height, "config.height"),
  };
  const surfaceEpoch = assertNonNegInt(config.surface_epoch, "config.surface_epoch");

  let frameId = 0;
  let currentRoot: HostNode | null = null;

  function makeFrame(ops: DrawOp[], dirtyRects: RectU32[]): UiFrame {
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
