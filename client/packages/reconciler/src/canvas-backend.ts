import {
  resolveCacheUri,
  type SceneOp,
  type TextStyle
} from '@tvos/protocol';
import {
  DirtyLayoutCache,
  type LayoutBox,
  type LayoutNodeInput
} from './layout.js';
import {
  computeLineHeight,
  defaultMeasureTextWidth,
  layoutTextLines,
  type FontWeight,
  type TextWidthMeasurer
} from './text-layout.js';

export const TV_VIEWPORT_WIDTH = 1920;
export const TV_VIEWPORT_HEIGHT = 1080;
export const PREVIEW_WIDTH = 640;
export const PREVIEW_HEIGHT = 360;

export type AnimatedProperty = 'opacity' | 'scale' | 'translateX' | 'translateY';

const ANIMATED_PROPERTIES: readonly AnimatedProperty[] = [
  'opacity',
  'scale',
  'translateX',
  'translateY'
];

const NON_LAYOUT_STYLE_KEYS = new Set<string>([
  'backgroundColor',
  'borderRadius',
  'borderWidth',
  'borderColor',
  'overflow',
  'opacity',
  'scale',
  'translateX',
  'translateY',
  'transitionMs',
  'color',
  'textAlign'
]);

export interface TransitionEntry {
  from: number;
  to: number;
  startMs: number;
  durationMs: number;
}

export interface SceneNode extends LayoutNodeInput {
  transitions: Map<AnimatedProperty, TransitionEntry>;
  parentId: number | null;
}

export interface CursorOverlayState {
  x: number;
  y: number;
  visible: boolean;
  pressed?: boolean;
}

export interface SceneNodeSnapshot {
  id: number;
  type: 'root' | 'view' | 'text' | 'image';
  style: TextStyle;
  text?: string;
  src?: string;
  maxLines?: number;
  children: number[];
  layout: LayoutBox;
}

export interface SceneSnapshot {
  viewport: { width: number; height: number };
  layoutPassCount: number;
  nodes: Record<number, SceneNodeSnapshot>;
}

export interface CanvasLike {
  width: number;
  height: number;
  getContext(type: '2d'): CanvasRenderingContext2D | null;
  toBlob?: (
    callback: (blob: Blob | null) => void,
    type?: string,
    quality?: number
  ) => void;
  toDataURL?: (type?: string, quality?: number) => string;
  convertToBlob?: (options?: {
    type?: string;
    quality?: number;
  }) => Promise<Blob>;
}

export const DEFAULT_MAX_IMAGE_CACHE_ENTRIES = 192;
export const DEFAULT_MAX_IMAGE_CACHE_BYTES = 32 * 1024 * 1024;
export const DEFAULT_IMAGE_ERROR_COOLDOWN_MS = 15_000;

export interface CanvasBackendOptions {
  viewportWidth?: number;
  viewportHeight?: number;
  cacheBaseUrl?: string;
  baseHttpUrl?: string;
  maxImageCacheEntries?: number;
  maxImageCacheBytes?: number;
  imageErrorCooldownMs?: number;
  coalesceFrames?: boolean;
  now?: () => number;
  createPreviewCanvas?: (width: number, height: number) => CanvasLike;
  imageLoader?: (
    resolvedUri: string,
    onLoad: (image: CanvasImageSource) => void,
    onError: () => void
  ) => void;
}

export interface ImageCacheStats {
  size: number;
  capacity: number;
  bytes: number;
  maxBytes: number;
  hits: number;
  misses: number;
}

export function resolveBackendImageUri(
  src: string,
  baseHttpUrl?: string,
  cacheBaseUrl?: string
): string {
  if (!src) {
    return '';
  }
  const rawBase = baseHttpUrl ?? cacheBaseUrl;
  const cleanBase =
    rawBase && rawBase.trim().length > 0
      ? rawBase.trim().replace(/\/+$/, '')
      : undefined;
  const resolved = resolveCacheUri(src, cleanBase);
  if (!resolved) {
    return '';
  }
  if (
    cleanBase &&
    src.startsWith('https://') &&
    !src.startsWith(`${cleanBase}/`) &&
    src !== cleanBase
  ) {
    return `${cleanBase}/cache/img?url=${encodeURIComponent(resolved)}`;
  }
  return resolved;
}

interface CachedImage {
  status: 'loading' | 'loaded' | 'error';
  image?: CanvasImageSource;
  estimatedBytes: number;
  failedAtMs?: number;
}

function estimateImageBytes(image: CanvasImageSource | undefined): number {
  if (!image || typeof image !== 'object') {
    return 0;
  }
  const candidate = image as {
    naturalWidth?: number;
    naturalHeight?: number;
    width?: number;
    height?: number;
  };
  const w =
    typeof candidate.naturalWidth === 'number' && candidate.naturalWidth > 0
      ? candidate.naturalWidth
      : typeof candidate.width === 'number' && candidate.width > 0
        ? candidate.width
        : 0;
  const h =
    typeof candidate.naturalHeight === 'number' && candidate.naturalHeight > 0
      ? candidate.naturalHeight
      : typeof candidate.height === 'number' && candidate.height > 0
        ? candidate.height
        : 0;
  if (w > 0 && h > 0) {
    return w * h * 4;
  }
  return 64 * 64 * 4;
}

export function easeOutCubic(t: number): number {
  const clamped = t < 0 ? 0 : t > 1 ? 1 : t;
  return 1 - Math.pow(1 - clamped, 3);
}

export function rgbaToCss(color: number): string {
  const unsigned = color >>> 0;
  const r = (unsigned >>> 24) & 0xff;
  const g = (unsigned >>> 16) & 0xff;
  const b = (unsigned >>> 8) & 0xff;
  const a = (unsigned & 0xff) / 255;
  return `rgba(${r}, ${g}, ${b}, ${Number(a.toFixed(4))})`;
}

export function interpolateTransition(
  entry: TransitionEntry,
  nowMs: number
): number {
  if (entry.durationMs <= 0 || nowMs >= entry.startMs + entry.durationMs) {
    return entry.to;
  }
  if (nowMs <= entry.startMs) {
    return entry.from;
  }
  const t = (nowMs - entry.startMs) / entry.durationMs;
  return entry.from + (entry.to - entry.from) * easeOutCubic(t);
}

function getDefaultAnimatedValue(prop: AnimatedProperty): number {
  if (prop === 'opacity' || prop === 'scale') {
    return 1;
  }
  return 0;
}

export function getStaticAnimatedValue(
  style: TextStyle,
  prop: AnimatedProperty
): number {
  const val = style[prop];
  return typeof val === 'number' && Number.isFinite(val)
    ? val
    : getDefaultAnimatedValue(prop);
}

export function getNodeAnimatedValue(
  node: SceneNode,
  prop: AnimatedProperty,
  nowMs: number
): number {
  const entry = node.transitions.get(prop);
  if (entry) {
    return interpolateTransition(entry, nowMs);
  }
  return getStaticAnimatedValue(node.style, prop);
}

export function interpolateNodeTransitions(
  node: SceneNode,
  nowMs: number
): Record<AnimatedProperty, number> {
  return {
    opacity: getNodeAnimatedValue(node, 'opacity', nowMs),
    scale: getNodeAnimatedValue(node, 'scale', nowMs),
    translateX: getNodeAnimatedValue(node, 'translateX', nowMs),
    translateY: getNodeAnimatedValue(node, 'translateY', nowMs)
  };
}

function roundRectPath(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  width: number,
  height: number,
  radius: number
): void {
  const r = Math.max(0, Math.min(radius, width / 2, height / 2));
  ctx.beginPath();
  if (r <= 0) {
    ctx.rect(x, y, width, height);
    return;
  }
  ctx.moveTo(x + r, y);
  ctx.lineTo(x + width - r, y);
  ctx.arcTo(x + width, y, x + width, y + r, r);
  ctx.lineTo(x + width, y + height - r);
  ctx.arcTo(x + width, y + height, x + width - r, y + height, r);
  ctx.lineTo(x + r, y + height);
  ctx.arcTo(x, y + height, x, y + height - r, r);
  ctx.lineTo(x, y + r);
  ctx.arcTo(x, y, x + r, y, r);
  ctx.closePath();
}

function decodeBase64DataUrl(dataUrl: string): Uint8Array {
  const commaIdx = dataUrl.indexOf(',');
  if (commaIdx === -1) {
    return new Uint8Array(0);
  }
  const base64 = dataUrl.slice(commaIdx + 1);
  if (typeof atob !== 'function') {
    return new Uint8Array(0);
  }
  const binary = atob(base64);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) {
    bytes[i] = binary.charCodeAt(i);
  }
  return bytes;
}

function defaultCreatePreviewCanvas(width: number, height: number): CanvasLike {
  if (typeof document !== 'undefined' && typeof document.createElement === 'function') {
    const el = document.createElement('canvas');
    el.width = width;
    el.height = height;
    return el;
  }
  if (typeof OffscreenCanvas !== 'undefined') {
    return new OffscreenCanvas(width, height) as unknown as CanvasLike;
  }
  throw new Error(
    'Cannot capture JPEG preview: neither document.createElement("canvas") nor OffscreenCanvas is available.'
  );
}

export class CanvasBackend {
  private readonly viewportWidth: number;
  private readonly viewportHeight: number;
  private readonly now: () => number;
  private readonly createPreviewCanvas: (width: number, height: number) => CanvasLike;
  private readonly imageLoader?: CanvasBackendOptions['imageLoader'];
  private readonly maxImageCacheEntries: number;
  private readonly maxImageCacheBytes: number;
  private readonly imageErrorCooldownMs: number;
  private readonly coalesceFrames: boolean;
  private cacheBaseUrl?: string;
  private baseHttpUrl?: string;
  private imageCacheBytes = 0;
  private imageCacheHits = 0;
  private imageCacheMisses = 0;

  private readonly nodes = new Map<number, SceneNode>();
  private readonly layoutCache = new DirtyLayoutCache();
  private readonly imageCache = new Map<string, CachedImage>();
  private readonly imageSrcById = new Map<number, string>();

  private canvas: CanvasLike | null = null;
  private ctx: CanvasRenderingContext2D | null = null;
  private previewCanvas: CanvasLike | null = null;
  private rafId: number | null = null;
  private renderScheduled = false;
  private lastRenderMs = Number.NEGATIVE_INFINITY;
  private cursorOverlay: CursorOverlayState | null = null;
  private overlayRenderer: ((ctx: CanvasRenderingContext2D) => void) | null = null;

  constructor(options: CanvasBackendOptions = {}) {
    this.viewportWidth = options.viewportWidth ?? TV_VIEWPORT_WIDTH;
    this.viewportHeight = options.viewportHeight ?? TV_VIEWPORT_HEIGHT;
    this.cacheBaseUrl = options.cacheBaseUrl;
    this.baseHttpUrl = options.baseHttpUrl;
    this.maxImageCacheEntries = Math.max(
      1,
      Math.floor(options.maxImageCacheEntries ?? DEFAULT_MAX_IMAGE_CACHE_ENTRIES)
    );
    this.maxImageCacheBytes = Math.max(
      1,
      Math.floor(options.maxImageCacheBytes ?? DEFAULT_MAX_IMAGE_CACHE_BYTES)
    );
    this.imageErrorCooldownMs = Math.max(
      0,
      Math.floor(options.imageErrorCooldownMs ?? DEFAULT_IMAGE_ERROR_COOLDOWN_MS)
    );
    this.coalesceFrames = options.coalesceFrames ?? true;
    this.now =
      options.now ??
      (() =>
        typeof performance !== 'undefined' && typeof performance.now === 'function'
          ? performance.now()
          : Date.now());
    this.createPreviewCanvas =
      options.createPreviewCanvas ?? defaultCreatePreviewCanvas;
    this.imageLoader = options.imageLoader;

    this.nodes.set(0, {
      id: 0,
      type: 'root',
      style: {
        display: 'flex',
        flexDirection: 'column',
        width: this.viewportWidth,
        height: this.viewportHeight
      },
      children: [],
      transitions: new Map(),
      parentId: null
    });
  }

  setCacheBaseUrl(baseUrl?: string): void {
    if (this.cacheBaseUrl === baseUrl) {
      return;
    }
    this.cacheBaseUrl = baseUrl;
    this.imageCache.clear();
    this.imageCacheBytes = 0;
    this.requestRender();
  }

  setBaseHttpUrl(baseUrl?: string): void {
    if (this.baseHttpUrl === baseUrl) {
      return;
    }
    this.baseHttpUrl = baseUrl;
    this.imageCache.clear();
    this.imageCacheBytes = 0;
    this.requestRender();
  }

  prefetchImage(src: string): void {
    this.ensureImageLoaded(src);
  }

  getImageCacheStats(): ImageCacheStats {
    return {
      size: this.imageCache.size,
      capacity: this.maxImageCacheEntries,
      bytes: this.imageCacheBytes,
      maxBytes: this.maxImageCacheBytes,
      hits: this.imageCacheHits,
      misses: this.imageCacheMisses
    };
  }

  attachCanvas(canvas: CanvasLike): void {
    this.canvas = canvas;
    if (canvas.width !== this.viewportWidth) {
      canvas.width = this.viewportWidth;
    }
    if (canvas.height !== this.viewportHeight) {
      canvas.height = this.viewportHeight;
    }
    this.ctx = canvas.getContext('2d');
    this.renderFrame();
  }

  setCursorOverlay(cursor: CursorOverlayState | null): void {
    this.cursorOverlay = cursor ? { ...cursor } : null;
    this.requestRender();
  }

  setOverlayRenderer(
    renderer: ((ctx: CanvasRenderingContext2D) => void) | null
  ): void {
    this.overlayRenderer = renderer;
    this.requestRender();
  }

  applyOps(ops: SceneOp[]): void {
    if (ops.length === 0) {
      return;
    }
    const nowMs = this.now();

    for (let i = 0; i < ops.length; i += 1) {
      const op = ops[i];
      switch (op[0]) {
        case 1: {
          const [, id, style] = op;
          this.nodes.set(id, {
            id,
            type: 'view',
            style: { ...style },
            children: [],
            transitions: new Map(),
            parentId: null
          });
          this.layoutCache.markDirty();
          break;
        }
        case 2: {
          const [, id, text, style, maxLines] = op;
          this.nodes.set(id, {
            id,
            type: 'text',
            text,
            style: { ...style },
            maxLines,
            children: [],
            transitions: new Map(),
            parentId: null
          });
          this.layoutCache.markDirty();
          break;
        }
        case 3: {
          const [, id, src, style] = op;
          this.nodes.set(id, {
            id,
            type: 'image',
            style: { ...style },
            children: [],
            transitions: new Map(),
            parentId: null
          });
          this.imageSrcById.set(id, src);
          this.ensureImageLoaded(src);
          this.layoutCache.markDirty();
          break;
        }
        case 4: {
          const [, id, stylePatch] = op;
          const node = this.nodes.get(id);
          if (!node) {
            break;
          }
          const durationMs =
            typeof stylePatch.transitionMs === 'number'
              ? stylePatch.transitionMs
              : typeof node.style.transitionMs === 'number'
                ? node.style.transitionMs
                : 0;

          const prevValues: Partial<Record<AnimatedProperty, number>> = {};
          for (let p = 0; p < ANIMATED_PROPERTIES.length; p += 1) {
            const prop = ANIMATED_PROPERTIES[p];
            if (prop in stylePatch) {
              prevValues[prop] = getNodeAnimatedValue(node, prop, nowMs);
            }
          }

          let affectsLayout = false;
          const patchKeys = Object.keys(stylePatch) as Array<keyof TextStyle>;
          for (let k = 0; k < patchKeys.length; k += 1) {
            const key = patchKeys[k];
            const val = stylePatch[key];
            if (val === undefined) {
              delete node.style[key];
            } else {
              (node.style as Record<string, unknown>)[key] = val;
            }
            if (!NON_LAYOUT_STYLE_KEYS.has(key)) {
              affectsLayout = true;
            }
          }

          for (let p = 0; p < ANIMATED_PROPERTIES.length; p += 1) {
            const prop = ANIMATED_PROPERTIES[p];
            if (!(prop in stylePatch)) {
              continue;
            }
            const fromVal = prevValues[prop]!;
            const toVal = getStaticAnimatedValue(node.style, prop);
            if (durationMs > 0 && !Object.is(fromVal, toVal)) {
              node.transitions.set(prop, {
                from: fromVal,
                to: toVal,
                startMs: nowMs,
                durationMs
              });
            } else if (durationMs <= 0) {
              node.transitions.delete(prop);
            }
          }

          if (affectsLayout) {
            this.layoutCache.markDirty();
          }
          break;
        }
        case 5: {
          const [, id, text] = op;
          const node = this.nodes.get(id);
          if (node && node.type === 'text') {
            node.text = text;
            this.layoutCache.markDirty();
          }
          break;
        }
        case 6: {
          const [, id, src] = op;
          if (this.nodes.has(id)) {
            this.imageSrcById.set(id, src);
            this.ensureImageLoaded(src);
          }
          break;
        }
        case 7: {
          const [, parentId, childId] = op;
          const parent = this.nodes.get(parentId);
          const child = this.nodes.get(childId);
          if (parent && child) {
            this.detachChild(child);
            parent.children.push(childId);
            child.parentId = parentId;
            this.layoutCache.markDirty();
          }
          break;
        }
        case 8: {
          const [, parentId, childId, beforeId] = op;
          const parent = this.nodes.get(parentId);
          const child = this.nodes.get(childId);
          if (parent && child) {
            this.detachChild(child);
            const idx = parent.children.indexOf(beforeId);
            if (idx === -1) {
              parent.children.push(childId);
            } else {
              parent.children.splice(idx, 0, childId);
            }
            child.parentId = parentId;
            this.layoutCache.markDirty();
          }
          break;
        }
        case 9: {
          const [, parentId, childId] = op;
          const parent = this.nodes.get(parentId);
          const child = this.nodes.get(childId);
          if (parent) {
            const idx = parent.children.indexOf(childId);
            if (idx !== -1) {
              parent.children.splice(idx, 1);
            }
          }
          if (child && child.parentId === parentId) {
            child.parentId = null;
          }
          this.layoutCache.markDirty();
          break;
        }
        case 10: {
          const [, id] = op;
          if (id === 0) {
            break;
          }
          const node = this.nodes.get(id);
          if (node) {
            this.detachChild(node);
            node.transitions.clear();
            this.nodes.delete(id);
            this.imageSrcById.delete(id);
            this.layoutCache.markDirty();
          }
          break;
        }
      }
    }

    this.ensureLayout();
    this.scheduleTransitionLoopIfActive(nowMs);
    if (
      this.coalesceFrames &&
      typeof requestAnimationFrame === 'function' &&
      nowMs - this.lastRenderMs < 16
    ) {
      this.requestRender();
    } else {
      this.renderFrame(nowMs);
    }
  }

  ensureLayout(): ReadonlyMap<number, LayoutBox> {
    return this.layoutCache.ensureLayout(
      this.nodes,
      0,
      this.viewportWidth,
      this.viewportHeight,
      this.getTextMeasurer()
    );
  }

  getNode(id: number): SceneNode | undefined {
    return this.nodes.get(id);
  }

  getLayoutPassCount(): number {
    return this.layoutCache.getPassCount();
  }

  hasActiveTransitions(nowMs = this.now()): boolean {
    for (const node of this.nodes.values()) {
      for (const entry of node.transitions.values()) {
        if (nowMs < entry.startMs + entry.durationMs) {
          return true;
        }
      }
    }
    return false;
  }

  getSceneSnapshot(): SceneSnapshot {
    const boxes = this.ensureLayout();
    const out: Record<number, SceneNodeSnapshot> = {};
    for (const [id, node] of this.nodes.entries()) {
      out[id] = {
        id,
        type: node.type,
        style: { ...node.style },
        ...(node.type === 'text'
          ? { text: node.text ?? '', maxLines: node.maxLines ?? 0 }
          : {}),
        ...(node.type === 'image'
          ? { src: this.imageSrcById.get(id) ?? '' }
          : {}),
        children: [...node.children],
        layout: boxes.get(id) ?? {
          x: 0,
          y: 0,
          width: 0,
          height: 0,
          visible: false
        }
      };
    }
    return {
      viewport: { width: this.viewportWidth, height: this.viewportHeight },
      layoutPassCount: this.layoutCache.getPassCount(),
      nodes: out
    };
  }

  renderFrame(nowMs = this.now()): void {
    if (!this.ctx) {
      return;
    }
    this.lastRenderMs = nowMs;
    this.pruneCompletedTransitions(nowMs);
    this.ctx.clearRect(0, 0, this.viewportWidth, this.viewportHeight);
    this.paintScene(this.ctx, nowMs);

    if (this.cursorOverlay && this.cursorOverlay.visible) {
      this.paintCursorOverlay(this.ctx, this.cursorOverlay);
    }
    if (this.overlayRenderer) {
      this.overlayRenderer(this.ctx);
    }
  }

  paintScene(ctx: CanvasRenderingContext2D, nowMs = this.now()): void {
    const boxes = this.ensureLayout();
    const measurer = this.getTextMeasurer(ctx);
    this.paintNode(0, ctx, boxes, nowMs, measurer);
  }

  async capturePreviewJpeg(quality = 0.72): Promise<Uint8Array> {
    if (!this.previewCanvas) {
      this.previewCanvas = this.createPreviewCanvas(PREVIEW_WIDTH, PREVIEW_HEIGHT);
    }
    const previewCanvas = this.previewCanvas;
    if (previewCanvas.width !== PREVIEW_WIDTH) {
      previewCanvas.width = PREVIEW_WIDTH;
    }
    if (previewCanvas.height !== PREVIEW_HEIGHT) {
      previewCanvas.height = PREVIEW_HEIGHT;
    }
    const pCtx = previewCanvas.getContext('2d');
    if (!pCtx) {
      throw new Error('Failed to acquire 2D context for 640x360 preview canvas.');
    }

    pCtx.save();
    pCtx.fillStyle = '#000000';
    pCtx.fillRect(0, 0, PREVIEW_WIDTH, PREVIEW_HEIGHT);
    pCtx.scale(
      PREVIEW_WIDTH / this.viewportWidth,
      PREVIEW_HEIGHT / this.viewportHeight
    );
    // Capture strictly the 1920x1080 UI SceneGraph plane (no video or overlay)
    this.paintScene(pCtx, this.now());
    pCtx.restore();

    if (typeof previewCanvas.toBlob === 'function') {
      const blob = await new Promise<Blob | null>((resolve) => {
        previewCanvas.toBlob!((result) => resolve(result), 'image/jpeg', quality);
      });
      if (blob) {
        const buffer = await blob.arrayBuffer();
        return new Uint8Array(buffer);
      }
    }

    if (typeof previewCanvas.convertToBlob === 'function') {
      const blob = await previewCanvas.convertToBlob({
        type: 'image/jpeg',
        quality
      });
      const buffer = await blob.arrayBuffer();
      return new Uint8Array(buffer);
    }

    if (typeof previewCanvas.toDataURL === 'function') {
      const dataUrl = previewCanvas.toDataURL('image/jpeg', quality);
      return decodeBase64DataUrl(dataUrl);
    }

    throw new Error('Preview canvas does not support toBlob, convertToBlob, or toDataURL.');
  }

  destroy(): void {
    if (
      this.rafId !== null &&
      typeof cancelAnimationFrame === 'function'
    ) {
      cancelAnimationFrame(this.rafId);
      this.rafId = null;
    }
    this.renderScheduled = false;
    this.canvas = null;
    this.ctx = null;
    this.previewCanvas = null;
    this.nodes.clear();
    this.imageCache.clear();
    this.imageCacheBytes = 0;
    this.imageSrcById.clear();
    this.cursorOverlay = null;
    this.overlayRenderer = null;
  }

  private detachChild(child: SceneNode): void {
    if (child.parentId === null) {
      return;
    }
    const oldParent = this.nodes.get(child.parentId);
    if (oldParent) {
      const idx = oldParent.children.indexOf(child.id);
      if (idx !== -1) {
        oldParent.children.splice(idx, 1);
      }
    }
    child.parentId = null;
  }

  private getTextMeasurer(ctx?: CanvasRenderingContext2D | null): TextWidthMeasurer {
    const activeCtx = ctx ?? this.ctx;
    if (!activeCtx || typeof activeCtx.measureText !== 'function') {
      return defaultMeasureTextWidth;
    }
    return (text: string, fontSize: number, fontWeight: FontWeight): number => {
      activeCtx.font = `${fontWeight} ${fontSize}px system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif`;
      return activeCtx.measureText(text).width;
    };
  }

  private touchImageCacheEntry(resolved: string): CachedImage | undefined {
    const existing = this.imageCache.get(resolved);
    if (!existing) {
      return undefined;
    }
    this.imageCache.delete(resolved);
    this.imageCache.set(resolved, existing);
    return existing;
  }

  private deleteImageCacheEntry(resolved: string): void {
    const existing = this.imageCache.get(resolved);
    if (!existing) {
      return;
    }
    this.imageCacheBytes = Math.max(0, this.imageCacheBytes - existing.estimatedBytes);
    this.imageCache.delete(resolved);
  }

  private evictImageCacheIfNeeded(protectKey?: string): void {
    for (const key of Array.from(this.imageCache.keys())) {
      if (
        this.imageCache.size <= this.maxImageCacheEntries &&
        this.imageCacheBytes <= this.maxImageCacheBytes
      ) {
        break;
      }
      if (key === protectKey && this.imageCache.size === 1) {
        break;
      }
      if (key === protectKey) {
        continue;
      }
      this.deleteImageCacheEntry(key);
    }
  }

  private setImageCacheEntry(resolved: string, entry: CachedImage): void {
    if (this.imageCache.has(resolved)) {
      this.deleteImageCacheEntry(resolved);
    }
    this.imageCache.set(resolved, entry);
    this.imageCacheBytes += entry.estimatedBytes;
    this.evictImageCacheIfNeeded(resolved);
  }

  private markImageLoaded(
    resolved: string,
    entry: CachedImage,
    image: CanvasImageSource
  ): void {
    const bytes = estimateImageBytes(image);
    const inCache = this.imageCache.get(resolved) === entry;
    if (inCache) {
      this.imageCacheBytes = Math.max(
        0,
        this.imageCacheBytes - entry.estimatedBytes
      );
    }
    entry.status = 'loaded';
    entry.image = image;
    entry.estimatedBytes = bytes;
    entry.failedAtMs = undefined;
    if (inCache) {
      this.imageCacheBytes += bytes;
      this.evictImageCacheIfNeeded(resolved);
    }
    this.requestRender();
  }

  private markImageError(resolved: string, entry: CachedImage): void {
    const inCache = this.imageCache.get(resolved) === entry;
    if (inCache) {
      this.imageCacheBytes = Math.max(
        0,
        this.imageCacheBytes - entry.estimatedBytes
      );
    }
    entry.status = 'error';
    entry.image = undefined;
    entry.estimatedBytes = 0;
    entry.failedAtMs = this.now();
  }

  private ensureImageLoaded(src: string): void {
    if (!src) {
      return;
    }
    const resolved = resolveBackendImageUri(src, this.baseHttpUrl, this.cacheBaseUrl);
    if (!resolved) {
      return;
    }
    const existing = this.imageCache.get(resolved);
    if (existing) {
      if (existing.status === 'error') {
        const elapsed = this.now() - (existing.failedAtMs ?? 0);
        if (elapsed < this.imageErrorCooldownMs) {
          return;
        }
        this.deleteImageCacheEntry(resolved);
      } else {
        this.touchImageCacheEntry(resolved);
        this.imageCacheHits += 1;
        return;
      }
    }
    this.imageCacheMisses += 1;

    const entry: CachedImage = { status: 'loading', estimatedBytes: 0 };
    this.setImageCacheEntry(resolved, entry);

    if (this.imageLoader) {
      this.imageLoader(
        resolved,
        (image) => {
          this.markImageLoaded(resolved, entry, image);
        },
        () => {
          this.markImageError(resolved, entry);
        }
      );
      return;
    }

    if (typeof Image !== 'undefined') {
      const img = new Image();
      img.crossOrigin = 'anonymous';
      img.onload = () => {
        this.markImageLoaded(resolved, entry, img);
      };
      img.onerror = () => {
        this.markImageError(resolved, entry);
      };
      img.src = resolved;
    }
  }

  private requestRender(): void {
    if (!this.ctx || this.renderScheduled) {
      return;
    }
    if (typeof requestAnimationFrame === 'function') {
      this.renderScheduled = true;
      requestAnimationFrame(() => {
        this.renderScheduled = false;
        this.renderFrame();
      });
    } else {
      this.renderFrame();
    }
  }

  private scheduleTransitionLoopIfActive(nowMs: number): void {
    if (this.rafId !== null || typeof requestAnimationFrame !== 'function') {
      return;
    }
    if (!this.hasActiveTransitions(nowMs)) {
      return;
    }

    const tick = () => {
      this.rafId = null;
      const currentMs = this.now();
      this.renderFrame(currentMs);
      if (this.hasActiveTransitions(currentMs)) {
        this.rafId = requestAnimationFrame(tick);
      }
    };

    this.rafId = requestAnimationFrame(tick);
  }

  private pruneCompletedTransitions(nowMs: number): void {
    for (const node of this.nodes.values()) {
      for (const [prop, entry] of node.transitions.entries()) {
        if (nowMs >= entry.startMs + entry.durationMs) {
          node.transitions.delete(prop);
        }
      }
    }
  }

  private paintNode(
    nodeId: number,
    ctx: CanvasRenderingContext2D,
    boxes: ReadonlyMap<number, LayoutBox>,
    nowMs: number,
    measurer: TextWidthMeasurer
  ): void {
    const node = this.nodes.get(nodeId);
    const box = boxes.get(nodeId);
    if (!node || !box || !box.visible) {
      return;
    }

    const opacity = getNodeAnimatedValue(node, 'opacity', nowMs);
    if (opacity <= 0) {
      return;
    }

    const scale = getNodeAnimatedValue(node, 'scale', nowMs);
    const tx = getNodeAnimatedValue(node, 'translateX', nowMs);
    const ty = getNodeAnimatedValue(node, 'translateY', nowMs);
    const style = node.style;
    const radius = typeof style.borderRadius === 'number' ? style.borderRadius : 0;

    ctx.save();
    if (opacity < 1) {
      ctx.globalAlpha *= Math.max(0, Math.min(1, opacity));
    }

    if (tx !== 0 || ty !== 0 || scale !== 1) {
      const cx = box.x + box.width / 2;
      const cy = box.y + box.height / 2;
      ctx.translate(cx + tx, cy + ty);
      ctx.scale(scale, scale);
      ctx.translate(-cx, -cy);
    }

    if (
      typeof style.backgroundColor === 'number' &&
      (style.backgroundColor & 0xff) > 0
    ) {
      roundRectPath(ctx, box.x, box.y, box.width, box.height, radius);
      ctx.fillStyle = rgbaToCss(style.backgroundColor);
      ctx.fill();
    }

    if (style.overflow === 'hidden') {
      roundRectPath(ctx, box.x, box.y, box.width, box.height, radius);
      ctx.clip();
    }

    if (node.type === 'image') {
      const rawSrc = this.imageSrcById.get(node.id) ?? '';
      const resolved = resolveBackendImageUri(rawSrc, this.baseHttpUrl, this.cacheBaseUrl);
      const cached = resolved ? this.touchImageCacheEntry(resolved) : undefined;
      if (cached && cached.status === 'loaded' && cached.image) {
        if (radius > 0 && style.overflow !== 'hidden') {
          ctx.save();
          roundRectPath(ctx, box.x, box.y, box.width, box.height, radius);
          ctx.clip();
          ctx.drawImage(cached.image, box.x, box.y, box.width, box.height);
          ctx.restore();
        } else {
          ctx.drawImage(cached.image, box.x, box.y, box.width, box.height);
        }
      }
    } else if (node.type === 'text' && node.text) {
      const basePad = typeof style.padding === 'number' ? style.padding : 0;
      const padH =
        typeof style.paddingHorizontal === 'number'
          ? style.paddingHorizontal
          : basePad;
      const padV =
        typeof style.paddingVertical === 'number' ? style.paddingVertical : basePad;
      const innerX = box.x + padH;
      const innerY = box.y + padV;
      const innerW = Math.max(0, box.width - padH * 2);

      const fontSize = typeof style.fontSize === 'number' ? style.fontSize : 24;
      const fontWeight: FontWeight = style.fontWeight ?? 400;
      const maxLines = typeof node.maxLines === 'number' ? node.maxLines : 0;
      const lineHeight = computeLineHeight(fontSize);
      const lines = layoutTextLines(
        node.text,
        innerW,
        maxLines,
        fontSize,
        fontWeight,
        measurer
      );

      const color = typeof style.color === 'number' ? style.color : 0xf2f3f5ff;
      const textAlign = style.textAlign ?? 'left';

      ctx.font = `${fontWeight} ${fontSize}px system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif`;
      ctx.fillStyle = rgbaToCss(color);
      ctx.textBaseline = 'top';
      ctx.textAlign = textAlign;

      const drawX =
        textAlign === 'center'
          ? innerX + innerW / 2
          : textAlign === 'right'
            ? innerX + innerW
            : innerX;

      for (let i = 0; i < lines.length; i += 1) {
        ctx.fillText(lines[i], drawX, innerY + i * lineHeight);
      }
    }

    for (let i = 0; i < node.children.length; i += 1) {
      this.paintNode(node.children[i], ctx, boxes, nowMs, measurer);
    }

    if (
      typeof style.borderWidth === 'number' &&
      style.borderWidth > 0 &&
      typeof style.borderColor === 'number' &&
      (style.borderColor & 0xff) > 0
    ) {
      const bw = style.borderWidth;
      const inset = bw / 2;
      roundRectPath(
        ctx,
        box.x + inset,
        box.y + inset,
        Math.max(0, box.width - bw),
        Math.max(0, box.height - bw),
        Math.max(0, radius - inset)
      );
      ctx.lineWidth = bw;
      ctx.strokeStyle = rgbaToCss(style.borderColor);
      ctx.stroke();
    }

    ctx.restore();
  }

  private paintCursorOverlay(
    ctx: CanvasRenderingContext2D,
    cursor: CursorOverlayState
  ): void {
    ctx.save();
    ctx.beginPath();
    ctx.arc(cursor.x, cursor.y, cursor.pressed ? 14 : 11, 0, Math.PI * 2);
    ctx.fillStyle = cursor.pressed
      ? 'rgba(0, 210, 198, 0.45)'
      : 'rgba(255, 255, 255, 0.35)';
    ctx.fill();
    ctx.lineWidth = 2.5;
    ctx.strokeStyle = '#FFFFFF';
    ctx.stroke();
    ctx.restore();
  }
}
