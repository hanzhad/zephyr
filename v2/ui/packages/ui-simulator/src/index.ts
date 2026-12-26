import type {
  ClientCommand,
  ColorRgba,
  CoreEvent,
  DrawOp,
  MediaItem,
  RectU32,
  TextureFormat,
  TextureKey,
  UvRect,
} from "../../contracts-ts/src/index.ts";
import {
  createFocusState,
  handleKey,
  type FocusCommand,
  type FocusKey,
  type FocusState,
  type PlaybackPhase as FocusPlaybackPhase,
} from "../../ui-focus/src/index.ts";
import {
  createKernelClient,
  type KernelClient,
  type KernelTransport,
} from "../../ui-kernel-client/src/index.ts";
import type { Unsubscribe } from "../../ui-ports/src/index.ts";
import {
  createHostRoot,
  type HostRootConfig,
  type UiFrame,
} from "../../ui-react-host/src/index.ts";
import {
  createCatalogScreen,
  createEmptyScreen,
  createErrorScreen,
  createHomeScreen,
  createPlayerScreen,
  createSearchScreen,
  createSettingsScreen,
  renderScreenToHostElement,
  type SettingsSectionSpec,
  type TvScreenSpec,
} from "../../ui-screen-tv/src/index.ts";
import {
  selectAudioViewModel,
  selectPlayerViewModel,
  type CatalogFilter,
} from "../../ui-viewmodels/src/index.ts";

export type SimulatorScreenName =
  | "Home"
  | "Catalog"
  | "Search"
  | "Settings"
  | "Player"
  | "Error"
  | "Empty";

export interface MountScreenParams {
  readonly title?: string;
  readonly message?: string;
  readonly retryLabel?: string;
  readonly filter?: CatalogFilter;
  readonly query?: string;
}

export interface FakeKernelTransport extends KernelTransport {
  readonly sent: ClientCommand[];
  emit(event: CoreEvent): void;
}

export interface UiSimulatorOptions {
  readonly viewport: HostRootConfig;
  readonly items?: readonly MediaItem[];
  readonly sections?: readonly SettingsSectionSpec[];
  readonly transport?: KernelTransport;
  readonly onError?: (error: unknown) => void;
}

export interface SimulatorFrameResult {
  readonly screen: TvScreenSpec;
  readonly frame: UiFrame;
  readonly focus: FocusState;
  readonly command: FocusCommand;
}

export interface UiSimulator {
  readonly transport: KernelTransport;
  readonly client: KernelClient;
  mountScreen(
    screen: SimulatorScreenName,
    params?: MountScreenParams,
  ): SimulatorFrameResult;
  dispatchKey(key: FocusKey): SimulatorFrameResult;
  getFocusState(): FocusState;
  getLastError(): unknown;
  dispose(): void;
}

function toFocusPlaybackPhase(phase: string): FocusPlaybackPhase {
  if (
    phase === "Resolving" ||
    phase === "Playing" ||
    phase === "Paused" ||
    phase === "Idle"
  ) {
    return phase;
  }
  return "Idle";
}

export function createFakeKernelTransport(): FakeKernelTransport {
  const sent: ClientCommand[] = [];
  const listeners = new Map<number, (event: CoreEvent) => void>();
  let nextListenerId = 1;

  return {
    sent,

    send(command: ClientCommand): Promise<void> {
      sent.push(command);
      return Promise.resolve();
    },

    subscribe(listener: (event: CoreEvent) => void): Unsubscribe {
      const id = nextListenerId++;
      listeners.set(id, listener);
      let active = true;
      return () => {
        if (!active) {
          return;
        }
        active = false;
        listeners.delete(id);
      };
    },

    emit(event: CoreEvent): void {
      for (const listener of [...listeners.values()]) {
        listener(event);
      }
    },
  };
}

export function createUiSimulator(options: UiSimulatorOptions): UiSimulator {
  const viewport: HostRootConfig = {
    width: options.viewport.width,
    height: options.viewport.height,
    surface_epoch: options.viewport.surface_epoch,
  };
  const items: readonly MediaItem[] = options.items ? [...options.items] : [];
  const sections: readonly SettingsSectionSpec[] = options.sections
    ? options.sections.map((section) => ({
        id: section.id,
        label: section.label,
        items: [...section.items],
      }))
    : [];
  const transport = options.transport ?? createFakeKernelTransport();
  const client = createKernelClient(transport);
  const host = createHostRoot(viewport);

  const eventLog: CoreEvent[] = [];
  let disposed = false;
  let hasMounted = false;
  let currentScreen: SimulatorScreenName = "Home";
  let currentParams: MountScreenParams = {};
  let lastError: unknown = null;

  let focus: FocusState = createFocusState({
    routeStack: [{ screen: currentScreen }],
    activePane: "rail",
    railIndex: 0,
    detailIndex: 0,
    playbackPhase: toFocusPlaybackPhase(client.getPlaybackSnapshot().phase),
    playbackGen: client.getPlaybackSnapshot().gen,
    sections: sections.map((section) => ({
      id: section.id,
      items: section.items,
    })),
  });

  const unsubscribe = client.subscribe((event: CoreEvent) => {
    if (disposed) {
      return;
    }
    eventLog.push(event);
    if (typeof event === "object" && event !== null && "PlaybackState" in event) {
      const snap = event.PlaybackState.snapshot;
      focus = {
        ...focus,
        playbackPhase: toFocusPlaybackPhase(snap.phase),
        playbackGen: snap.gen,
      };
    }
  });

  function buildScreen(
    screenName: SimulatorScreenName,
    params: MountScreenParams,
  ): TvScreenSpec {
    switch (screenName) {
      case "Home":
        return createHomeScreen({
          items,
          focus,
          ...(params.title !== undefined ? { title: params.title } : {}),
        });
      case "Catalog":
        return createCatalogScreen({
          items,
          focus,
          ...(params.filter !== undefined ? { filter: params.filter } : {}),
          ...(params.title !== undefined ? { title: params.title } : {}),
        });
      case "Search":
        return createSearchScreen({
          items,
          query: params.query ?? "",
          focus,
          ...(params.title !== undefined ? { title: params.title } : {}),
        });
      case "Settings":
        return createSettingsScreen({
          sections,
          focus,
        });
      case "Player": {
        const playback = client.getPlaybackSnapshot();
        const matched =
          playback.media_id !== null
            ? items.find((item) => item.id === playback.media_id) ?? null
            : null;
        return createPlayerScreen({
          player: selectPlayerViewModel(playback, matched),
          audio: selectAudioViewModel(client.getAudioSnapshot(), eventLog),
          focus,
        });
      }
      case "Error":
        return createErrorScreen({
          title: params.title ?? "Error",
          message: params.message ?? "",
          ...(params.retryLabel !== undefined
            ? { retryLabel: params.retryLabel }
            : {}),
        });
      case "Empty":
        return createEmptyScreen({
          title: params.title ?? "Empty",
          message: params.message ?? "",
        });
    }
  }

  function renderFrame(screen: TvScreenSpec, forceMount: boolean): UiFrame {
    const element = renderScreenToHostElement(screen, viewport);
    if (forceMount || !hasMounted) {
      hasMounted = true;
      return host.mount(element);
    }
    return host.update(element);
  }

  function ensureActive(): void {
    if (disposed) {
      throw new Error("UiSimulator has been disposed");
    }
  }

  return {
    transport,
    client,

    mountScreen(
      screenName: SimulatorScreenName,
      params: MountScreenParams = {},
    ): SimulatorFrameResult {
      ensureActive();
      currentScreen = screenName;
      currentParams = { ...params };
      const playback = client.getPlaybackSnapshot();
      focus = createFocusState({
        routeStack: [{ screen: screenName }],
        activePane: "rail",
        railIndex: 0,
        detailIndex: 0,
        playbackPhase: toFocusPlaybackPhase(playback.phase),
        playbackGen: playback.gen,
        sections: sections.map((section) => ({
          id: section.id,
          items: section.items,
        })),
      });
      const screen = buildScreen(currentScreen, currentParams);
      const frame = renderFrame(screen, true);
      return { screen, frame, focus, command: null };
    },

    dispatchKey(key: FocusKey): SimulatorFrameResult {
      ensureActive();
      const result = handleKey(focus, key);
      focus = result.state;
      if (result.command !== null) {
        void client.send(result.command).catch((error: unknown) => {
          lastError = error;
          if (!disposed && options.onError !== undefined) {
            options.onError(error);
          }
        });
      }
      const screen = buildScreen(currentScreen, currentParams);
      const frame = renderFrame(screen, false);
      return { screen, frame, focus, command: result.command };
    },

    getFocusState(): FocusState {
      return focus;
    },

    getLastError(): unknown {
      return lastError;
    },

    dispose(): void {
      if (disposed) {
        return;
      }
      disposed = true;
      unsubscribe();
      client.dispose();
      host.unmount();
    },
  };
}

function clampRect(rect: RectU32, bounds: RectU32): RectU32 {
  const x0 = Math.max(rect.x, bounds.x);
  const y0 = Math.max(rect.y, bounds.y);
  const x1 = Math.min(rect.x + rect.width, bounds.x + bounds.width);
  const y1 = Math.min(rect.y + rect.height, bounds.y + bounds.height);
  if (x1 <= x0 || y1 <= y0) {
    return { x: x0, y: y0, width: 0, height: 0 };
  }
  return { x: x0, y: y0, width: x1 - x0, height: y1 - y0 };
}

function blendPixel(
  pixels: Uint8Array,
  width: number,
  x: number,
  y: number,
  r: number,
  g: number,
  b: number,
  a: number,
): void {
  if (a <= 0) {
    return;
  }
  const off = (y * width + x) * 4;
  if (a >= 255) {
    pixels[off] = r;
    pixels[off + 1] = g;
    pixels[off + 2] = b;
    pixels[off + 3] = 255;
    return;
  }
  const sa = a / 255;
  const invSa = 1 - sa;
  const dstA = pixels[off + 3] / 255;
  const outA = sa + dstA * invSa;
  if (outA <= 1e-6) {
    pixels[off] = 0;
    pixels[off + 1] = 0;
    pixels[off + 2] = 0;
    pixels[off + 3] = 0;
    return;
  }
  pixels[off] = Math.min(
    255,
    Math.max(0, Math.round((r * sa + pixels[off] * dstA * invSa) / outA)),
  );
  pixels[off + 1] = Math.min(
    255,
    Math.max(0, Math.round((g * sa + pixels[off + 1] * dstA * invSa) / outA)),
  );
  pixels[off + 2] = Math.min(
    255,
    Math.max(0, Math.round((b * sa + pixels[off + 2] * dstA * invSa) / outA)),
  );
  pixels[off + 3] = Math.min(255, Math.max(0, Math.round(outA * 255)));
}

function roundedRectSdf(px: number, py: number, dst: RectU32, radius: number): number {
  const halfW = dst.width * 0.5;
  const halfH = dst.height * 0.5;
  const r = Math.max(0, Math.min(radius, Math.min(halfW, halfH)));
  const cx = dst.x + halfW;
  const cy = dst.y + halfH;
  const qx = Math.abs(px - cx) - (halfW - r);
  const qy = Math.abs(py - cy) - (halfH - r);
  const outside = Math.hypot(Math.max(qx, 0), Math.max(qy, 0));
  const inside = Math.min(Math.max(qx, qy), 0);
  return outside + inside - r;
}

function fillRect(
  pixels: Uint8Array,
  width: number,
  dst: RectU32,
  clip: RectU32,
  color: ColorRgba,
  radius: number,
): void {
  const bounded = clampRect(dst, clip);
  if (bounded.width === 0 || bounded.height === 0) {
    return;
  }
  const yEnd = bounded.y + bounded.height;
  const xEnd = bounded.x + bounded.width;
  if (radius > 0) {
    for (let y = bounded.y; y < yEnd; y++) {
      const py = y + 0.5;
      for (let x = bounded.x; x < xEnd; x++) {
        const dist = roundedRectSdf(x + 0.5, py, dst, radius);
        const coverage = Math.min(1, Math.max(0, 0.5 - dist));
        if (coverage <= 0) {
          continue;
        }
        const alpha = Math.min(255, Math.max(0, Math.round(color.a * coverage)));
        blendPixel(pixels, width, x, y, color.r, color.g, color.b, alpha);
      }
    }
    return;
  }
  for (let y = bounded.y; y < yEnd; y++) {
    for (let x = bounded.x; x < xEnd; x++) {
      blendPixel(pixels, width, x, y, color.r, color.g, color.b, color.a);
    }
  }
}

function fillShadowQuad(
  pixels: Uint8Array,
  width: number,
  dst: RectU32,
  clip: RectU32,
  color: ColorRgba,
  spread: number,
  radius: number,
): void {
  const bounded = clampRect(dst, clip);
  if (bounded.width === 0 || bounded.height === 0) {
    return;
  }
  const falloff = Math.max(1, spread);
  const yEnd = bounded.y + bounded.height;
  const xEnd = bounded.x + bounded.width;
  for (let y = bounded.y; y < yEnd; y++) {
    const py = y + 0.5;
    for (let x = bounded.x; x < xEnd; x++) {
      const dist = roundedRectSdf(x + 0.5, py, dst, radius);
      if (dist >= 0) {
        continue;
      }
      const coverage = Math.min(1, Math.max(0, -dist / falloff));
      if (coverage <= 0) {
        continue;
      }
      const alpha = Math.min(255, Math.max(0, Math.round(color.a * coverage)));
      blendPixel(pixels, width, x, y, color.r, color.g, color.b, alpha);
    }
  }
}

function fillLinearGradient(
  pixels: Uint8Array,
  width: number,
  dst: RectU32,
  clip: RectU32,
  start: ColorRgba,
  end: ColorRgba,
  angleDeg: number,
): void {
  const bounded = clampRect(dst, clip);
  if (bounded.width === 0 || bounded.height === 0) {
    return;
  }
  const rad = (angleDeg * Math.PI) / 180;
  const dx = Math.cos(rad);
  const dy = Math.sin(rad);
  const halfLen = 0.5 * (Math.abs(dx) + Math.abs(dy));
  const invSpan = halfLen > 1e-6 ? 1 / (2 * halfLen) : 0;
  const w = Math.max(1, dst.width);
  const h = Math.max(1, dst.height);
  const yEnd = bounded.y + bounded.height;
  const xEnd = bounded.x + bounded.width;

  for (let y = bounded.y; y < yEnd; y++) {
    const ny = (y + 0.5 - dst.y) / h - 0.5;
    for (let x = bounded.x; x < xEnd; x++) {
      const nx = (x + 0.5 - dst.x) / w - 0.5;
      const t = Math.min(1, Math.max(0, (nx * dx + ny * dy + halfLen) * invSpan));
      const r = Math.min(255, Math.max(0, Math.round(start.r + (end.r - start.r) * t)));
      const g = Math.min(255, Math.max(0, Math.round(start.g + (end.g - start.g) * t)));
      const b = Math.min(255, Math.max(0, Math.round(start.b + (end.b - start.b) * t)));
      const a = Math.min(255, Math.max(0, Math.round(start.a + (end.a - start.a) * t)));
      blendPixel(pixels, width, x, y, r, g, b, a);
    }
  }
}

export interface SimulatorTexture {
  readonly width: number;
  readonly height: number;
  readonly format: TextureFormat;
  readonly pixels: Uint8Array;
}

export type SimulatorTextureCache = ReadonlyMap<string | number, SimulatorTexture>;

function mulU8(a: number, b: number): number {
  return Math.floor((a * b + 127) / 255);
}

function resolveTexture(
  textures: SimulatorTextureCache | undefined,
  key: TextureKey,
): SimulatorTexture | undefined {
  if (!textures) {
    return undefined;
  }
  if ("GlyphAtlas" in key) {
    const id = key.GlyphAtlas;
    return (
      textures.get(id) ??
      textures.get(`GlyphAtlas:${id}`) ??
      textures.get(String(id))
    );
  }
  if ("Asset" in key) {
    const { id, variant } = key.Asset;
    return (
      textures.get(`Asset:${id}:${variant}`) ??
      textures.get(`${id}:${variant}`) ??
      textures.get(id)
    );
  }
  return undefined;
}

function fillTexturedQuad(
  pixels: Uint8Array,
  width: number,
  key: TextureKey,
  srcUv: UvRect,
  dst: RectU32,
  clip: RectU32,
  tint: ColorRgba,
  textures?: SimulatorTextureCache,
): void {
  const bounded = clampRect(dst, clip);
  if (bounded.width === 0 || bounded.height === 0) {
    return;
  }
  const tex = resolveTexture(textures, key);
  if (!tex || tex.width <= 0 || tex.height <= 0) {
    fillRect(pixels, width, dst, clip, tint, 0);
    return;
  }
  const texW = tex.width;
  const texH = tex.height;
  const requiredBytes = tex.format === "Alpha8" ? texW * texH : texW * texH * 4;
  if (!tex.pixels || tex.pixels.byteLength < requiredBytes) {
    fillRect(pixels, width, dst, clip, tint, 0);
    return;
  }

  const dstW = Math.max(1, dst.width);
  const dstH = Math.max(1, dst.height);
  const yEnd = bounded.y + bounded.height;
  const xEnd = bounded.x + bounded.width;

  for (let y = bounded.y; y < yEnd; y++) {
    const ny = (y - dst.y) / dstH;
    const v = Math.min(1, Math.max(0, srcUv.v0 + (srcUv.v1 - srcUv.v0) * ny));
    const ty = Math.min(texH - 1, Math.floor(v * texH));
    for (let x = bounded.x; x < xEnd; x++) {
      const nx = (x - dst.x) / dstW;
      const u = Math.min(1, Math.max(0, srcUv.u0 + (srcUv.u1 - srcUv.u0) * nx));
      const tx = Math.min(texW - 1, Math.floor(u * texW));
      const idx = ty * texW + tx;
      if (tex.format === "Alpha8") {
        const a = mulU8(tint.a, tex.pixels[idx]);
        blendPixel(pixels, width, x, y, tint.r, tint.g, tint.b, a);
      } else {
        const off = idx * 4;
        const r = mulU8(tex.pixels[off], tint.r);
        const g = mulU8(tex.pixels[off + 1], tint.g);
        const b = mulU8(tex.pixels[off + 2], tint.b);
        const a = mulU8(tex.pixels[off + 3], tint.a);
        blendPixel(pixels, width, x, y, r, g, b, a);
      }
    }
  }
}

export function renderFrameToRgba(
  frame: UiFrame,
  width?: number,
  height?: number,
  textures?: SimulatorTextureCache,
): Uint8Array {
  if (!frame || typeof frame !== "object" || !frame.viewport) {
    throw new Error("renderFrameToRgba requires a valid UiFrame with viewport");
  }
  const resolvedWidth = width ?? frame.viewport.width;
  const resolvedHeight = height ?? frame.viewport.height;
  if (
    !Number.isInteger(resolvedWidth) ||
    !Number.isInteger(resolvedHeight) ||
    resolvedWidth <= 0 ||
    resolvedHeight <= 0
  ) {
    throw new Error(
      `renderFrameToRgba viewport must be positive integers, got ${resolvedWidth}x${resolvedHeight}`,
    );
  }

  const pixels = new Uint8Array(resolvedWidth * resolvedHeight * 4);
  const clipStack: RectU32[] = [{ x: 0, y: 0, width: resolvedWidth, height: resolvedHeight }];

  for (const op of frame.ops as readonly DrawOp[]) {
    const activeClip = clipStack[clipStack.length - 1];
    if (op === "PopClip") {
      if (clipStack.length > 1) {
        clipStack.pop();
      }
      continue;
    }
    if ("PushClip" in op) {
      clipStack.push(clampRect(op.PushClip.rect, activeClip));
    } else if ("Rect" in op) {
      fillRect(pixels, resolvedWidth, op.Rect.dst, activeClip, op.Rect.color, op.Rect.radius);
    } else if ("LinearGradient" in op) {
      fillLinearGradient(
        pixels,
        resolvedWidth,
        op.LinearGradient.dst,
        activeClip,
        op.LinearGradient.start,
        op.LinearGradient.end,
        op.LinearGradient.angle_deg,
      );
    } else if ("ShadowQuad" in op) {
      fillShadowQuad(
        pixels,
        resolvedWidth,
        op.ShadowQuad.dst,
        activeClip,
        op.ShadowQuad.color,
        op.ShadowQuad.spread,
        op.ShadowQuad.radius,
      );
    } else if ("TexturedQuad" in op) {
      fillTexturedQuad(
        pixels,
        resolvedWidth,
        op.TexturedQuad.key,
        op.TexturedQuad.src_uv,
        op.TexturedQuad.dst,
        activeClip,
        op.TexturedQuad.tint,
        textures,
      );
    }
  }

  return pixels;
}
