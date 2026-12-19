import { createElement } from 'react';
import { describe, expect, it } from 'vitest';
import { mountTvApp, Text, View, Image } from '../src/index.js';
import {
  CanvasHostBridge,
  PREVIEW_HEIGHT,
  PREVIEW_WIDTH,
  easeOutCubic,
  interpolateNodeTransitions,
  layoutTextLines,
  rgbaToCss,
  type CanvasLike
} from '../src/canvas.js';
import { CanvasBackend, resolveBackendImageUri } from '../src/canvas-backend.js';
import { resolveCacheUri } from '@tvos/protocol';

interface RecordedDrawCall {
  op: string;
  args: unknown[];
}

function createMockContext(calls: RecordedDrawCall[]): CanvasRenderingContext2D {
  const ctx: Record<string, unknown> = {
    globalAlpha: 1,
    fillStyle: '#000',
    strokeStyle: '#000',
    lineWidth: 1,
    font: '24px sans-serif',
    textBaseline: 'top',
    textAlign: 'left',
    save() {
      calls.push({ op: 'save', args: [] });
    },
    restore() {
      calls.push({ op: 'restore', args: [] });
    },
    clearRect(x: number, y: number, w: number, h: number) {
      calls.push({ op: 'clearRect', args: [x, y, w, h] });
    },
    fillRect(x: number, y: number, w: number, h: number) {
      calls.push({ op: 'fillRect', args: [x, y, w, h, ctx.fillStyle] });
    },
    beginPath() {
      calls.push({ op: 'beginPath', args: [] });
    },
    rect(x: number, y: number, w: number, h: number) {
      calls.push({ op: 'rect', args: [x, y, w, h] });
    },
    moveTo(x: number, y: number) {
      calls.push({ op: 'moveTo', args: [x, y] });
    },
    lineTo(x: number, y: number) {
      calls.push({ op: 'lineTo', args: [x, y] });
    },
    arcTo(x1: number, y1: number, x2: number, y2: number, r: number) {
      calls.push({ op: 'arcTo', args: [x1, y1, x2, y2, r] });
    },
    arc(x: number, y: number, r: number, s: number, e: number) {
      calls.push({ op: 'arc', args: [x, y, r, s, e] });
    },
    closePath() {
      calls.push({ op: 'closePath', args: [] });
    },
    fill() {
      calls.push({ op: 'fill', args: [ctx.fillStyle] });
    },
    stroke() {
      calls.push({ op: 'stroke', args: [ctx.strokeStyle, ctx.lineWidth] });
    },
    clip() {
      calls.push({ op: 'clip', args: [] });
    },
    translate(x: number, y: number) {
      calls.push({ op: 'translate', args: [x, y] });
    },
    scale(sx: number, sy: number) {
      calls.push({ op: 'scale', args: [sx, sy] });
    },
    fillText(text: string, x: number, y: number) {
      calls.push({ op: 'fillText', args: [text, x, y, ctx.fillStyle] });
    },
    drawImage(_img: unknown, x: number, y: number, w: number, h: number) {
      calls.push({ op: 'drawImage', args: [x, y, w, h] });
    },
    measureText(text: string) {
      return { width: text.length * 12 };
    }
  };
  return ctx as unknown as CanvasRenderingContext2D;
}

function createMockCanvas(
  width: number,
  height: number,
  calls: RecordedDrawCall[],
  jpegBytes: Uint8Array = new Uint8Array([0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10])
): CanvasLike {
  const ctx = createMockContext(calls);
  return {
    width,
    height,
    getContext: () => ctx,
    toBlob(cb) {
      cb({
        arrayBuffer: async () => jpegBytes.buffer.slice(0)
      } as Blob);
    }
  };
}

describe('CanvasHostBridge & CanvasBackend', () => {
  it('executes SceneOps on a mock 2D canvas, draws rounded rects, text, cache:// images, and cursor overlay', () => {
    const mainCalls: RecordedDrawCall[] = [];
    const loadedUris: string[] = [];

    const bridge = new CanvasHostBridge({
      now: () => 1000,
      imageLoader: (resolvedUri, onLoad) => {
        loadedUris.push(resolvedUri);
        onLoad({} as CanvasImageSource);
      }
    });

    const mainCanvas = createMockCanvas(1920, 1080, mainCalls);
    bridge.attachCanvas(mainCanvas);

    const app = mountTvApp(
      createElement(
        View,
        {
          style: {
            width: 1920,
            height: 1080,
            backgroundColor: 0x0e1117ff,
            padding: 64,
            overflow: 'hidden'
          }
        },
        createElement(
          View,
          {
            style: {
              width: 320,
              height: 180,
              backgroundColor: 0x1a202cff,
              borderRadius: 16,
              borderWidth: 3,
              borderColor: 0xffffffff
            }
          },
          createElement(Image, {
            src: 'cache://poster/movie_1',
            style: { width: 320, height: 120 }
          }),
          createElement(
            Text,
            {
              maxLines: 1,
              style: { fontSize: 26, fontWeight: 600, color: 0xf2f3f5ff }
            },
            'Ночной эфир'
          )
        )
      ),
      bridge
    );

    expect(loadedUris).toHaveLength(1);
    expect(loadedUris[0]).toMatch(/^data:image\/svg\+xml;utf8,/);

    const snapshot = bridge.getSceneSnapshot();
    expect(snapshot.viewport).toEqual({ width: 1920, height: 1080 });
    expect(Object.keys(snapshot.nodes).length).toBe(5);

    expect(mainCalls.some((c) => c.op === 'clip')).toBe(true);
    expect(mainCalls.some((c) => c.op === 'drawImage')).toBe(true);
    expect(
      mainCalls.some(
        (c) => c.op === 'fillText' && c.args[0] === 'Ночной эфир'
      )
    ).toBe(true);
    expect(
      mainCalls.some(
        (c) => c.op === 'stroke' && c.args[0] === rgbaToCss(0xffffffff) && c.args[1] === 3
      )
    ).toBe(true);

    // Cursor overlay renders when enabled
    mainCalls.length = 0;
    bridge.setCursorOverlay({ x: 960, y: 540, visible: true, pressed: true });
    expect(mainCalls.some((c) => c.op === 'arc' && c.args[0] === 960 && c.args[1] === 540)).toBe(
      true
    );

    app.unmount();
    bridge.destroy();
  });

  it('interpolates transitionMs with ease-out cubic at t=0, t=0.5, and t=1 without layout recomputation', () => {
    let clockMs = 1000;
    const bridge = new CanvasHostBridge({
      now: () => clockMs
    });

    const app = mountTvApp(
      createElement(View, {
        style: {
          width: 400,
          height: 240,
          opacity: 0.92,
          scale: 1,
          translateX: 0,
          translateY: 0
        }
      }),
      bridge
    );

    const passCountBefore = bridge.getBackend().getLayoutPassCount();

    app.update(
      createElement(View, {
        style: {
          width: 400,
          height: 240,
          opacity: 1,
          scale: 1.05,
          translateX: 20,
          translateY: -10,
          transitionMs: 200
        }
      })
    );

    // Paint-only properties must NOT trigger a Flexbox layout recomputation
    expect(bridge.getBackend().getLayoutPassCount()).toBe(passCountBefore);

    const node = bridge.getBackend().getNode(1)!;
    expect(node).toBeDefined();

    // t = 0 (1000 ms)
    const at0 = interpolateNodeTransitions(node, 1000);
    expect(at0.opacity).toBeCloseTo(0.92, 6);
    expect(at0.scale).toBeCloseTo(1.0, 6);
    expect(at0.translateX).toBeCloseTo(0, 6);
    expect(at0.translateY).toBeCloseTo(0, 6);

    // t = 0.5 (1100 ms) -> easeOutCubic(0.5) = 0.875
    expect(easeOutCubic(0.5)).toBeCloseTo(0.875, 6);
    const atHalf = interpolateNodeTransitions(node, 1100);
    expect(atHalf.opacity).toBeCloseTo(0.92 + (1 - 0.92) * 0.875, 6);
    expect(atHalf.scale).toBeCloseTo(1 + 0.05 * 0.875, 6);
    expect(atHalf.translateX).toBeCloseTo(20 * 0.875, 6);
    expect(atHalf.translateY).toBeCloseTo(-10 * 0.875, 6);

    // t = 1.0 (1200 ms)
    const at1 = interpolateNodeTransitions(node, 1200);
    expect(at1.opacity).toBeCloseTo(1, 6);
    expect(at1.scale).toBeCloseTo(1.05, 6);
    expect(at1.translateX).toBeCloseTo(20, 6);
    expect(at1.translateY).toBeCloseTo(-10, 6);

    app.unmount();
    bridge.destroy();
  });

  it('truncates wrapped text with ellipsis when exceeding maxLines', () => {
    const fixedMeasurer = (text: string) => text.length * 10;

    const singleLineFit = layoutTextLines('Hello', 100, 1, 24, 400, fixedMeasurer);
    expect(singleLineFit).toEqual(['Hello']);

    const truncatedTwoLines = layoutTextLines(
      'Alpha Bravo Charlie Delta Echo',
      120,
      2,
      24,
      400,
      fixedMeasurer
    );
    expect(truncatedTwoLines).toHaveLength(2);
    expect(truncatedTwoLines[1].endsWith('…')).toBe(true);
    expect(fixedMeasurer(truncatedTwoLines[1])).toBeLessThanOrEqual(120);
  });

  it('captures strictly 640x360 JPEG UI preview via toBlob and toDataURL fallback', async () => {
    const previewCalls: RecordedDrawCall[] = [];
    const expectedJpeg = new Uint8Array([0xff, 0xd8, 0xff, 0xdb, 0x11, 0x22]);

    const bridge = new CanvasHostBridge({
      createPreviewCanvas: (w, h) => createMockCanvas(w, h, previewCalls, expectedJpeg)
    });

    bridge.setCursorOverlay({ x: 500, y: 500, visible: true });

    const app = mountTvApp(
      createElement(
        View,
        { style: { width: 1920, height: 1080, backgroundColor: 0x0e1117ff } },
        createElement(Text, { maxLines: 1, style: { fontSize: 48 } }, 'Preview UI')
      ),
      bridge
    );

    const bytes = await bridge.capturePreviewJpeg(0.72);
    expect(bytes).toEqual(expectedJpeg);

    // Preview canvas filled 640x360 and scaled UI plane by 640/1920 x 360/1080
    expect(
      previewCalls.some(
        (c) =>
          c.op === 'fillRect' &&
          c.args[0] === 0 &&
          c.args[1] === 0 &&
          c.args[2] === PREVIEW_WIDTH &&
          c.args[3] === PREVIEW_HEIGHT
      )
    ).toBe(true);
    expect(
      previewCalls.some(
        (c) =>
          c.op === 'scale' &&
          Math.abs((c.args[0] as number) - 640 / 1920) < 1e-6 &&
          Math.abs((c.args[1] as number) - 360 / 1080) < 1e-6
      )
    ).toBe(true);
    // Preview captures strictly the UI SceneGraph (no pointer cursor overlay)
    expect(previewCalls.some((c) => c.op === 'arc')).toBe(false);

    // Verify toDataURL fallback when toBlob returns null
    const fallbackCalls: RecordedDrawCall[] = [];
    const fallbackBridge = new CanvasHostBridge({
      createPreviewCanvas: (w, h) => ({
        width: w,
        height: h,
        getContext: () => createMockContext(fallbackCalls),
        toBlob(cb) {
          cb(null);
        },
        toDataURL() {
          // base64 for [0xff, 0xd8, 0xff]
          return 'data:image/jpeg;base64,/9j/';
        }
      })
    });
    const fallbackBytes = await fallbackBridge.capturePreviewJpeg(0.72);
    expect(fallbackBytes).toEqual(new Uint8Array([0xff, 0xd8, 0xff]));

    app.unmount();
    bridge.destroy();
    fallbackBridge.destroy();
  });

  it('reuses LRU-cached decoded images across unmount/remount and evicts oldest entries past capacity', () => {
    const fetchedUris: string[] = [];
    const bridge = new CanvasHostBridge({
      maxImageCacheEntries: 2,
      imageLoader: (resolvedUri, onLoad) => {
        fetchedUris.push(resolvedUri);
        onLoad({ id: resolvedUri } as unknown as CanvasImageSource);
      }
    });

    const app = mountTvApp(
      createElement(
        View,
        { style: { width: 800, height: 400 } },
        createElement(Image, { src: 'cache://poster/item_a', style: { width: 100, height: 100 } }),
        createElement(Image, { src: 'cache://poster/item_b', style: { width: 100, height: 100 } })
      ),
      bridge
    );
    expect(fetchedUris).toHaveLength(2);
    expect(bridge.getBackend().getImageCacheStats()).toMatchObject({
      size: 2,
      capacity: 2,
      hits: 0,
      misses: 2
    });
    expect(bridge.getBackend().getImageCacheStats().bytes).toBeGreaterThan(0);

    // Switch tab to item_a only (different tab key unmounts/remounts Image, bumping item_a to MRU),
    // then back to both item_a + item_b -> zero duplicate fetches
    app.update(
      createElement(
        View,
        { key: 'tab_2', style: { width: 800, height: 400 } },
        createElement(Image, { src: 'cache://poster/item_a', style: { width: 100, height: 100 } })
      )
    );
    app.update(
      createElement(
        View,
        { key: 'tab_1_again', style: { width: 800, height: 400 } },
        createElement(Image, { src: 'cache://poster/item_a', style: { width: 100, height: 100 } }),
        createElement(Image, { src: 'cache://poster/item_b', style: { width: 100, height: 100 } })
      )
    );
    expect(fetchedUris).toHaveLength(2);
    expect(bridge.getBackend().getImageCacheStats().hits).toBeGreaterThanOrEqual(3);

    // Touch item_a again so item_b is LRU, then insert item_c -> evicts item_b, retains item_a
    app.update(
      createElement(
        View,
        { key: 'tab_3', style: { width: 800, height: 400 } },
        createElement(Image, { src: 'cache://poster/item_a', style: { width: 100, height: 100 } }),
        createElement(Image, { src: 'cache://poster/item_c', style: { width: 100, height: 100 } })
      )
    );
    expect(fetchedUris).toHaveLength(3);
    expect(bridge.getBackend().getImageCacheStats().size).toBe(2);

    // Re-mounting item_a hits cache (still 3 fetches); re-mounting evicted item_b re-fetches (4 fetches)
    app.update(
      createElement(
        View,
        { key: 'tab_4', style: { width: 800, height: 400 } },
        createElement(Image, { src: 'cache://poster/item_a', style: { width: 100, height: 100 } }),
        createElement(Image, { src: 'cache://poster/item_b', style: { width: 100, height: 100 } })
      )
    );
    expect(fetchedUris).toHaveLength(4);

    app.unmount();
    bridge.destroy();
  });

  it('rewrites https:// image URLs through /cache/img when baseHttpUrl is set without modifying resolveCacheUri', () => {
    const rawHttps = 'https://cdn.example.com/posters/film_42.jpg';
    expect(resolveCacheUri(rawHttps)).toBe(rawHttps);
    expect(resolveCacheUri(rawHttps, 'http://127.0.0.1:8080')).toBe(rawHttps);

    expect(resolveBackendImageUri(rawHttps, 'http://127.0.0.1:8080/')).toBe(
      `http://127.0.0.1:8080/cache/img?url=${encodeURIComponent(rawHttps)}`
    );
    expect(resolveBackendImageUri('cache://poster/film_42', 'https://device.local:8080')).toBe(
      'https://device.local:8080/cache/poster/film_42'
    );

    const loadedUris: string[] = [];
    const backend = new CanvasBackend({
      baseHttpUrl: 'http://127.0.0.1:8080',
      imageLoader: (resolvedUri, onLoad) => {
        loadedUris.push(resolvedUri);
        onLoad({} as CanvasImageSource);
      }
    });
    backend.applyOps([
      [3, 1, rawHttps, { width: 200, height: 300 }],
      [7, 0, 1]
    ]);
    expect(loadedUris).toEqual([
      `http://127.0.0.1:8080/cache/img?url=${encodeURIComponent(rawHttps)}`
    ]);
    backend.destroy();
  });

  it('TC-14: enforces RGBA byte cap, self-origin proxy guard, 15s error cooldown, and prefetchImage', () => {
    let clockMs = 1_000;
    const loadedUris: string[] = [];
    let shouldFail = true;

    // Self-origin proxy guard: never double-proxy URLs already under baseHttpUrl
    expect(
      resolveBackendImageUri(
        'https://device.local:8443/cache/img?url=abc',
        'https://device.local:8443'
      )
    ).toBe('https://device.local:8443/cache/img?url=abc');

    const backend = new CanvasBackend({
      now: () => clockMs,
      maxImageCacheEntries: 10,
      maxImageCacheBytes: 100 * 100 * 4 * 2, // 2 images of 100x100 RGBA (80,000 bytes)
      imageErrorCooldownMs: 15_000,
      imageLoader: (resolvedUri, onLoad, onError) => {
        loadedUris.push(resolvedUri);
        if (resolvedUri.includes('flaky') && shouldFail) {
          onError();
          return;
        }
        onLoad({ naturalWidth: 100, naturalHeight: 100 } as unknown as CanvasImageSource);
      }
    });

    // Error cooldown: transient error is NOT retried before 15s, but IS retried after 15s
    backend.prefetchImage('https://cdn.example.com/flaky.jpg');
    expect(loadedUris).toHaveLength(1);
    clockMs += 10_000;
    backend.prefetchImage('https://cdn.example.com/flaky.jpg');
    expect(loadedUris).toHaveLength(1); // still in cooldown
    clockMs += 6_000; // 16s elapsed
    shouldFail = false;
    backend.prefetchImage('https://cdn.example.com/flaky.jpg');
    expect(loadedUris).toHaveLength(2); // retried & succeeded

    // Byte cap: loading 2 more 100x100 images evicts the oldest so bytes <= maxImageCacheBytes
    backend.prefetchImage('cache://poster/img_1');
    backend.prefetchImage('cache://poster/img_2');
    const stats = backend.getImageCacheStats();
    expect(stats.size).toBe(2);
    expect(stats.bytes).toBeLessThanOrEqual(stats.maxBytes);

    backend.destroy();
  });
});
