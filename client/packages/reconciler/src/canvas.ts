import type {
  ClientCommand,
  SceneOp,
  TvOsHostBridge,
  TvOsHostEvent
} from '@tvos/protocol';
import {
  CanvasBackend,
  type CanvasBackendOptions,
  type CanvasLike,
  type CursorOverlayState,
  type SceneSnapshot
} from './canvas-backend.js';

export interface CanvasHostBridgeOptions extends CanvasBackendOptions {
  onCommand?: (cmd: ClientCommand) => void;
}

export class CanvasHostBridge implements TvOsHostBridge {
  private readonly backend: CanvasBackend;
  private readonly eventListeners = new Set<(event: TvOsHostEvent) => void>();
  private commandHandler: ((cmd: ClientCommand) => void) | null;
  private destroyed = false;

  constructor(options: CanvasHostBridgeOptions = {}) {
    this.backend = new CanvasBackend(options);
    this.commandHandler = options.onCommand ?? null;
  }

  flushOps(ops: SceneOp[]): void {
    if (this.destroyed) {
      return;
    }
    this.backend.applyOps(ops);
  }

  sendCommand(cmd: ClientCommand): void {
    if (this.destroyed) {
      return;
    }
    this.commandHandler?.(cmd);
  }

  onEvent(cb: (event: TvOsHostEvent) => void): () => void {
    this.eventListeners.add(cb);
    return () => {
      this.eventListeners.delete(cb);
    };
  }

  emitEvent(event: TvOsHostEvent): void {
    if (this.destroyed) {
      return;
    }
    for (const listener of Array.from(this.eventListeners)) {
      listener(event);
    }
  }

  setCommandHandler(handler: ((cmd: ClientCommand) => void) | null): void {
    this.commandHandler = handler;
  }

  setCacheBaseUrl(baseUrl?: string): void {
    this.backend.setCacheBaseUrl(baseUrl);
  }

  prefetchImage(src: string): void {
    if (this.destroyed) {
      return;
    }
    this.backend.prefetchImage(src);
  }

  attachCanvas(canvas: HTMLCanvasElement | CanvasLike): void {
    if (this.destroyed) {
      return;
    }
    this.backend.attachCanvas(canvas);
  }

  setCursorOverlay(cursor: CursorOverlayState | null): void {
    if (this.destroyed) {
      return;
    }
    this.backend.setCursorOverlay(cursor);
  }

  setOverlayRenderer(
    renderer: ((ctx: CanvasRenderingContext2D) => void) | null
  ): void {
    if (this.destroyed) {
      return;
    }
    this.backend.setOverlayRenderer(renderer);
  }

  renderFrame(nowMs?: number): void {
    if (this.destroyed) {
      return;
    }
    this.backend.renderFrame(nowMs);
  }

  getSceneSnapshot(): SceneSnapshot {
    return this.backend.getSceneSnapshot();
  }

  capturePreviewJpeg(quality?: number): Promise<Uint8Array> {
    return this.backend.capturePreviewJpeg(quality);
  }

  getBackend(): CanvasBackend {
    return this.backend;
  }

  destroy(): void {
    if (this.destroyed) {
      return;
    }
    this.destroyed = true;
    this.eventListeners.clear();
    this.commandHandler = null;
    this.backend.destroy();
  }
}

export {
  CanvasBackend,
  DEFAULT_IMAGE_ERROR_COOLDOWN_MS,
  DEFAULT_MAX_IMAGE_CACHE_BYTES,
  DEFAULT_MAX_IMAGE_CACHE_ENTRIES,
  PREVIEW_HEIGHT,
  PREVIEW_WIDTH,
  TV_VIEWPORT_HEIGHT,
  TV_VIEWPORT_WIDTH,
  easeOutCubic,
  getNodeAnimatedValue,
  getStaticAnimatedValue,
  interpolateNodeTransitions,
  interpolateTransition,
  rgbaToCss,
  type AnimatedProperty,
  type CanvasBackendOptions,
  type CanvasLike,
  type CursorOverlayState,
  type ImageCacheStats,
  type SceneNode,
  type SceneNodeSnapshot,
  type SceneSnapshot,
  type TransitionEntry
} from './canvas-backend.js';

export {
  computeLayout,
  DirtyLayoutCache,
  type LayoutBox,
  type LayoutNodeInput
} from './layout.js';

export {
  computeLineHeight,
  defaultMeasureTextWidth,
  layoutTextLines,
  type FontWeight,
  type TextWidthMeasurer
} from './text-layout.js';
