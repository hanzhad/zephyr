import { describe, expect, it } from 'vitest';
import {
  DirtyLayoutCache,
  computeLayout,
  type LayoutNodeInput
} from '../src/layout.js';
import { CanvasBackend } from '../src/canvas-backend.js';
import type { TextStyle } from '@tvos/protocol';

function makeGraph(items: LayoutNodeInput[]): Map<number, LayoutNodeInput> {
  const map = new Map<number, LayoutNodeInput>();
  for (const item of items) {
    map.set(item.id, item);
  }
  return map;
}

describe('Flexbox layout engine (1920x1080)', () => {
  it('lays out row and column containers with padding, gap, and flexGrow', () => {
    const graph = makeGraph([
      {
        id: 0,
        type: 'root',
        style: {
          width: 1920,
          height: 1080,
          flexDirection: 'row',
          paddingHorizontal: 64,
          paddingVertical: 48,
          gap: 32
        },
        children: [1, 2]
      },
      {
        id: 1,
        type: 'view',
        style: { width: 280 },
        children: []
      },
      {
        id: 2,
        type: 'view',
        style: { flexGrow: 1, flexDirection: 'column', gap: 16 },
        children: [3, 4]
      },
      {
        id: 3,
        type: 'view',
        style: { height: 52 },
        children: []
      },
      {
        id: 4,
        type: 'view',
        style: { flexGrow: 1 },
        children: []
      }
    ]);

    const boxes = computeLayout(graph);
    // Inner active canvas: 1920 - 128 = 1792, 1080 - 96 = 984
    expect(boxes.get(1)).toEqual({
      x: 64,
      y: 48,
      width: 280,
      height: 984,
      visible: true
    });
    // Node 2 gets 1792 - 280 - 32 = 1480
    expect(boxes.get(2)).toEqual({
      x: 376,
      y: 48,
      width: 1480,
      height: 984,
      visible: true
    });
    expect(boxes.get(3)).toEqual({
      x: 376,
      y: 48,
      width: 1480,
      height: 52,
      visible: true
    });
    expect(boxes.get(4)).toEqual({
      x: 376,
      y: 116,
      width: 1480,
      height: 984 - 52 - 16,
      visible: true
    });
  });

  it('supports justifyContent: space-between, alignItems, and percentage sizing', () => {
    const graph = makeGraph([
      {
        id: 0,
        type: 'root',
        style: {
          width: 1000,
          height: 500,
          flexDirection: 'row',
          justifyContent: 'space-between',
          alignItems: 'center',
          padding: 50
        },
        children: [1, 2, 3]
      },
      {
        id: 1,
        type: 'view',
        style: { width: '20%', height: '50%' },
        children: []
      },
      {
        id: 2,
        type: 'view',
        style: { width: 100, height: 100 },
        children: []
      },
      {
        id: 3,
        type: 'view',
        style: { width: 120, height: 200 },
        children: []
      }
    ]);

    const boxes = computeLayout(graph, 0, 1000, 500);
    // innerW = 900, innerH = 400
    // child 1: 20% of 900 = 180, 50% of 400 = 200, y = 50 + (400 - 200)/2 = 150
    expect(boxes.get(1)).toEqual({
      x: 50,
      y: 150,
      width: 180,
      height: 200,
      visible: true
    });
    // Remaining space between 3 children: 900 - (180 + 100 + 120) = 500 -> stepGap = 250
    expect(boxes.get(2)).toEqual({
      x: 50 + 180 + 250,
      y: 50 + (400 - 100) / 2,
      width: 100,
      height: 100,
      visible: true
    });
    expect(boxes.get(3)).toEqual({
      x: 50 + 180 + 250 + 100 + 250,
      y: 50 + (400 - 200) / 2,
      width: 120,
      height: 200,
      visible: true
    });
  });

  it('positions absolute overlays and excludes display:none nodes from flow and gap', () => {
    const graph = makeGraph([
      {
        id: 0,
        type: 'root',
        style: {
          width: 1920,
          height: 1080,
          flexDirection: 'row',
          gap: 40
        },
        children: [1, 2, 3, 4]
      },
      {
        id: 1,
        type: 'view',
        style: { width: 200, height: 100 },
        children: []
      },
      {
        id: 2,
        type: 'view',
        style: { display: 'none', width: 500, height: 500 },
        children: [5]
      },
      {
        id: 5,
        type: 'text',
        text: 'Hidden',
        style: { fontSize: 24 },
        children: []
      },
      {
        id: 3,
        type: 'view',
        style: { width: 300, height: 100 },
        children: []
      },
      {
        id: 4,
        type: 'view',
        style: {
          position: 'absolute',
          right: 64,
          bottom: 48,
          width: 480,
          height: 270
        },
        children: []
      }
    ]);

    const boxes = computeLayout(graph);
    expect(boxes.get(1)?.x).toBe(0);
    expect(boxes.get(2)?.visible).toBe(false);
    expect(boxes.get(5)?.visible).toBe(false);
    // Node 3 follows node 1 directly with a single gap of 40 (node 2 skipped)
    expect(boxes.get(3)?.x).toBe(240);
    // Mini-player 480x270 pinned bottom-right with 64/48 margin
    expect(boxes.get(4)).toEqual({
      x: 1920 - 64 - 480,
      y: 1080 - 48 - 270,
      width: 480,
      height: 270,
      visible: true
    });
  });

  it('auto-sizes Text nodes when width/height are omitted and caches layout until dirty', () => {
    const graph = makeGraph([
      {
        id: 0,
        type: 'root',
        style: { width: 400, height: 400, padding: 20, flexDirection: 'column', gap: 10 },
        children: [1, 2]
      },
      {
        id: 1,
        type: 'text',
        text: 'Short heading',
        maxLines: 1,
        style: { fontSize: 32 },
        children: []
      },
      {
        id: 2,
        type: 'text',
        text: 'This is a longer description that should wrap across multiple lines inside the 360px column width',
        maxLines: 2,
        style: { fontSize: 22 },
        children: []
      }
    ]);

    const cache = new DirtyLayoutCache();
    expect(cache.isDirty()).toBe(true);
    const first = cache.ensureLayout(graph, 0, 400, 400);
    expect(cache.getPassCount()).toBe(1);
    expect(cache.isDirty()).toBe(false);

    const h1 = first.get(1)!;
    const h2 = first.get(2)!;
    expect(h1.width).toBe(360);
    expect(h1.height).toBeGreaterThan(32);
    expect(h2.y).toBe(20 + h1.height + 10);
    expect(h2.height).toBe(Math.ceil(22 * 1.3) * 2);

    // Calling ensureLayout again without markDirty skips recomputation
    cache.ensureLayout(graph, 0, 400, 400);
    expect(cache.getPassCount()).toBe(1);

    cache.markDirty();
    cache.ensureLayout(graph, 0, 400, 400);
    expect(cache.getPassCount()).toBe(2);
  });
});

describe('Flexbox layout BVA matrix (zero/negative, overflow/clamp, flex, positioning, wrapping)', () => {
  const ZERO_NEG_CASES = [
    { id: '0x0 root container', rootW: 0, rootH: 0, childStyle: { width: 0, height: 0 }, wantRoot: { width: 0, height: 0 }, wantChild: { x: 0, y: 0, width: 0, height: 0, visible: true } },
    { id: 'negative explicit child dimensions clamp to 0', rootW: 400, rootH: 300, childStyle: { width: -50, height: -1 }, wantRoot: { width: 400, height: 300 }, wantChild: { x: 0, y: 0, width: 0, height: 0, visible: true } },
    { id: 'negative root viewport clamps to 0', rootW: -10, rootH: -20, childStyle: { flexGrow: 1 }, wantRoot: { width: 0, height: 0 }, wantChild: { x: 0, y: 0, width: 0, height: 0, visible: true } },
    { id: 'NaN and Infinity child sizes fall back to stretch/intrinsic', rootW: 200, rootH: 100, childStyle: { width: Number.NaN, height: Number.POSITIVE_INFINITY }, wantRoot: { width: 200, height: 100 }, wantChild: { x: 0, y: 0, width: 200, height: 0, visible: true } },
  ] as const;

  it.each(ZERO_NEG_CASES)('handles $id', (tc) => {
    const graph = makeGraph([
      { id: 0, type: 'root', style: { flexDirection: 'column' }, children: [1] },
      { id: 1, type: 'view', style: tc.childStyle, children: [] }
    ]);
    const boxes = computeLayout(graph, 0, tc.rootW, tc.rootH);
    expect(boxes.get(0)).toEqual({ x: 0, y: 0, width: tc.wantRoot.width, height: tc.wantRoot.height, visible: true });
    expect(boxes.get(1)).toEqual(tc.wantChild);
  });

  it('returns empty map when rootId is missing and clamps image/empty-text intrinsic sizes', () => {
    const empty = computeLayout(makeGraph([]), 99, 1920, 1080);
    expect(empty.size).toBe(0);

    const graph = makeGraph([
      { id: 0, type: 'root', style: { flexDirection: 'row', alignItems: 'flex-start' }, children: [1, 2, 3] },
      { id: 1, type: 'image', style: {}, children: [] },
      { id: 2, type: 'image', style: { width: -40, height: -20 }, children: [] },
      { id: 3, type: 'text', text: '', style: { fontSize: 24 }, children: [] }
    ]);
    const boxes = computeLayout(graph, 0, 500, 200);
    expect(boxes.get(1)).toEqual({ x: 0, y: 0, width: 0, height: 0, visible: true });
    expect(boxes.get(2)).toEqual({ x: 0, y: 0, width: 0, height: 0, visible: true });
    expect(boxes.get(3)).toEqual({ x: 0, y: 0, width: 0, height: 0, visible: true });
  });

  const OVERFLOW_CASES = [
    { id: 'L-1 (1919px) fits with 1px spare, no shrink', childW: 1919, flexShrink: 1, wantW: 1919 },
    { id: 'L (1920px) exact viewport fit', childW: 1920, flexShrink: 1, wantW: 1920 },
    { id: 'L+1 (1921px) without shrink overflows to 1921', childW: 1921, flexShrink: 0, wantW: 1921 },
    { id: 'L+1 (1921px) with shrink:1 clamps to 1920', childW: 1921, flexShrink: 1, wantW: 1920 },
  ] as const;

  it.each(OVERFLOW_CASES)('viewport 1920px boundary: $id', (tc) => {
    const graph = makeGraph([
      { id: 0, type: 'root', style: { flexDirection: 'row' }, children: [1] },
      { id: 1, type: 'view', style: { width: tc.childW, height: 100, flexShrink: tc.flexShrink }, children: [] }
    ]);
    const boxes = computeLayout(graph, 0, 1920, 1080);
    expect(boxes.get(1)).toEqual({ x: 0, y: 0, width: tc.wantW, height: 100, visible: true });
  });

  it('clamps inner dimensions to 0 when padding exceeds container size', () => {
    const graph = makeGraph([
      { id: 0, type: 'root', style: { width: 100, height: 60, paddingHorizontal: 80, paddingVertical: 50, flexDirection: 'row' }, children: [1] },
      { id: 1, type: 'view', style: { flexGrow: 1 }, children: [] }
    ]);
    const boxes = computeLayout(graph, 0, 100, 60);
    expect(boxes.get(1)).toEqual({ x: 80, y: 50, width: 0, height: 0, visible: true });
  });

  const FLEX_GROW_SHRINK_CASES = [
    {
      id: 'proportional flexGrow 1:3 splits 400px into 100px and 300px',
      containerW: 400,
      gap: 0,
      a: { flexGrow: 1 },
      b: { flexGrow: 3 },
      wantA: { x: 0, width: 100 },
      wantB: { x: 100, width: 300 }
    },
    {
      id: 'negative flexGrow is ignored while positive flexGrow takes all free space',
      containerW: 400,
      gap: 0,
      a: { width: 50, flexGrow: -2 },
      b: { width: 50, flexGrow: 1 },
      wantA: { x: 0, width: 50 },
      wantB: { x: 50, width: 350 }
    },
    {
      id: 'weighted flexShrink reduces proportional to flexShrink * baseMain',
      containerW: 300,
      gap: 0,
      // totalBase = 400, overflow = 100; weights: 1*100=100, 1*300=300 -> reductions 25 and 75
      a: { width: 100, flexShrink: 1 },
      b: { width: 300, flexShrink: 1 },
      wantA: { x: 0, width: 75 },
      wantB: { x: 75, width: 225 }
    },
    {
      id: 'flexShrink:0 and negative flexShrink stay unshrunk while sibling absorbs overflow',
      containerW: 300,
      gap: 0,
      a: { width: 200, flexShrink: -1 },
      b: { width: 200, flexShrink: 1 },
      wantA: { x: 0, width: 200 },
      wantB: { x: 200, width: 100 }
    },
    {
      id: 'extreme overflow shrink clamps child width at 0 rather than negative',
      containerW: 100,
      gap: 20,
      // totalBase=300, gap=20, freeMain=-220; only b shrinks -> max(0, 100 - 220) = 0
      a: { width: 200, flexShrink: 0 },
      b: { width: 100, flexShrink: 1 },
      wantA: { x: 0, width: 200 },
      wantB: { x: 220, width: 0 }
    }
  ] as const;

  it.each(FLEX_GROW_SHRINK_CASES)('flex distribution: $id', (tc) => {
    const graph = makeGraph([
      { id: 0, type: 'root', style: { flexDirection: 'row', gap: tc.gap }, children: [1, 2] },
      { id: 1, type: 'view', style: { height: 50, ...tc.a }, children: [] },
      { id: 2, type: 'view', style: { height: 50, ...tc.b }, children: [] }
    ]);
    const boxes = computeLayout(graph, 0, tc.containerW, 100);
    expect(boxes.get(1)).toEqual({ x: tc.wantA.x, y: 0, width: tc.wantA.width, height: 50, visible: true });
    expect(boxes.get(2)).toEqual({ x: tc.wantB.x, y: 0, width: tc.wantB.width, height: 50, visible: true });
  });

  const ALIGN_JUSTIFY_CASES = [
    { id: 'padding overrides & negative gap clamped to 0', padding: 10, padH: 20, padV: 5, gap: -15, justify: 'flex-start' as const, align: 'flex-start' as const, want1: { x: 20, y: 5 }, want2: { x: 120, y: 5 } },
    { id: 'justifyContent: center & alignItems: center', padding: 0, padH: undefined, padV: undefined, gap: 20, justify: 'center' as const, align: 'center' as const, want1: { x: 90, y: 30 }, want2: { x: 210, y: 30 } },
    { id: 'justifyContent: flex-end & alignItems: flex-end', padding: 0, padH: undefined, padV: undefined, gap: 20, justify: 'flex-end' as const, align: 'flex-end' as const, want1: { x: 180, y: 60 }, want2: { x: 300, y: 60 } },
    { id: 'justifyContent: space-between expands stepGap above min gap', padding: 0, padH: undefined, padV: undefined, gap: 20, justify: 'space-between' as const, align: 'flex-start' as const, want1: { x: 0, y: 0 }, want2: { x: 300, y: 0 } },
  ] as const;

  it.each(ALIGN_JUSTIFY_CASES)('padding, gap & alignment: $id', (tc) => {
    const graph = makeGraph([
      {
        id: 0,
        type: 'root',
        style: {
          flexDirection: 'row',
          padding: tc.padding,
          ...(tc.padH !== undefined ? { paddingHorizontal: tc.padH } : {}),
          ...(tc.padV !== undefined ? { paddingVertical: tc.padV } : {}),
          gap: tc.gap,
          justifyContent: tc.justify,
          alignItems: tc.align
        },
        children: [1, 2]
      },
      { id: 1, type: 'view', style: { width: 100, height: 40 }, children: [] },
      { id: 2, type: 'view', style: { width: 100, height: 40 }, children: [] }
    ]);
    const boxes = computeLayout(graph, 0, 400, 100);
    expect(boxes.get(1)).toEqual({ x: tc.want1.x, y: tc.want1.y, width: 100, height: 40, visible: true });
    expect(boxes.get(2)).toEqual({ x: tc.want2.x, y: tc.want2.y, width: 100, height: 40, visible: true });
  });

  it('distinguishes relative flow offsets from absolute inset stretching and fallback positioning', () => {
    const graph = makeGraph([
      {
        id: 0,
        type: 'root',
        style: { flexDirection: 'row', padding: 20, gap: 10, alignItems: 'flex-start' },
        children: [1, 2, 3, 4, 5]
      },
      // Relative child: left wins over right, top wins over bottom; does not shift sibling 2
      { id: 1, type: 'view', style: { position: 'relative', width: 80, height: 40, left: 15, right: 99, top: 8, bottom: 99 }, children: [] },
      // Relative child using right/bottom negative offsets
      { id: 2, type: 'view', style: { position: 'relative', width: 80, height: 40, right: 5, bottom: 4 }, children: [] },
      // Absolute inset stretch: left+right and top+bottom
      { id: 3, type: 'view', style: { position: 'absolute', left: 30, right: 50, top: 10, bottom: 20 }, children: [] },
      // Absolute inset overflow clamps width to 0
      { id: 4, type: 'view', style: { position: 'absolute', left: 350, right: 350, top: 0, height: 25 }, children: [] },
      // Absolute without insets falls back to (x + pad.left, y + pad.top)
      { id: 5, type: 'view', style: { position: 'absolute', width: 60, height: 30 }, children: [] }
    ]);

    const boxes = computeLayout(graph, 0, 500, 200);
    expect(boxes.get(1)).toEqual({ x: 35, y: 28, width: 80, height: 40, visible: true });
    // Sibling 2 starts at innerX(20) + 80 + gap(10) = 110, shifted by right:5 (-5) and bottom:4 (-4)
    expect(boxes.get(2)).toEqual({ x: 105, y: 16, width: 80, height: 40, visible: true });
    // Absolute stretch on 500x200 parent
    expect(boxes.get(3)).toEqual({ x: 30, y: 10, width: 420, height: 170, visible: true });
    // Absolute left+right > parent width clamps width to 0
    expect(boxes.get(4)).toEqual({ x: 350, y: 0, width: 0, height: 25, visible: true });
    // Absolute fallback to parent padding origin
    expect(boxes.get(5)).toEqual({ x: 20, y: 20, width: 60, height: 30, visible: true });
  });

  it('handles nested containers, percentage sizing, deeply nested display:none, and deterministic text wrapping', () => {
    const fixedCharWidth = (text: string): number => text.length * 10;
    const graph = makeGraph([
      { id: 0, type: 'root', style: { flexDirection: 'column', padding: 10, gap: 10 }, children: [1, 2, 3] },
      // Nested row with 50% and 25% children + invalid percentage ignored
      { id: 1, type: 'view', style: { flexDirection: 'row', height: 100 }, children: [10, 11] },
      { id: 10, type: 'view', style: { width: '50%', height: '50%' }, children: [] },
      { id: 11, type: 'view', style: { width: '25%', height: '100%' }, children: [] },
      // Deeply nested display:none subtree (3 levels)
      { id: 2, type: 'view', style: { display: 'none', height: 200 }, children: [20] },
      { id: 20, type: 'view', style: { height: 100 }, children: [21] },
      { id: 21, type: 'text', text: 'Never shown', style: { fontSize: 20 }, children: [] },
      // Constrained column wrapping a 3-word text across 2 lines (10px/char, innerW=100px)
      // "alpha beta gamma" -> "alpha beta" (100px) + "gamma" (50px) = 2 lines * ceil(20 * 1.3 = 26) = 52px
      { id: 3, type: 'view', style: { width: 120, padding: 10, flexDirection: 'column' }, children: [30, 31] },
      { id: 30, type: 'text', text: 'alpha beta gamma', maxLines: 0, style: { fontSize: 20 }, children: [] },
      { id: 31, type: 'text', text: 'alpha beta gamma delta epsilon', maxLines: 1, style: { fontSize: 20 }, children: [] }
    ]);

    const boxes = computeLayout(graph, 0, 420, 400, fixedCharWidth);
    // innerW = 400 -> 50% = 200, 25% = 100
    expect(boxes.get(10)).toEqual({ x: 10, y: 10, width: 200, height: 50, visible: true });
    expect(boxes.get(11)).toEqual({ x: 210, y: 10, width: 100, height: 100, visible: true });

    // Entire hidden subtree is invisible with zero box
    expect(boxes.get(2)).toEqual({ x: 0, y: 0, width: 0, height: 0, visible: false });
    expect(boxes.get(20)).toEqual({ x: 0, y: 0, width: 0, height: 0, visible: false });
    expect(boxes.get(21)).toEqual({ x: 0, y: 0, width: 0, height: 0, visible: false });

    // Node 3 follows Node 1 directly (Node 2 skipped): y = 10 + 100 + 10 = 120
    // Text 30: 2 lines * 26 = 52; Text 31: capped at 1 line * 26 = 26; Node 3 height = 10 + 52 + 26 + 10 = 98
    expect(boxes.get(3)).toEqual({ x: 10, y: 120, width: 120, height: 98, visible: true });
    expect(boxes.get(30)).toEqual({ x: 20, y: 130, width: 100, height: 52, visible: true });
    expect(boxes.get(31)).toEqual({ x: 20, y: 182, width: 100, height: 26, visible: true });
  });

  const DIRTY_KEY_CASES: Array<{ id: string; patch: Partial<TextStyle>; expectRelayout: boolean }> = [
    { id: 'paint-only: backgroundColor', patch: { backgroundColor: 0x112233ff }, expectRelayout: false },
    { id: 'paint-only: borderRadius', patch: { borderRadius: 12 }, expectRelayout: false },
    { id: 'paint-only: borderWidth', patch: { borderWidth: 2 }, expectRelayout: false },
    { id: 'paint-only: borderColor', patch: { borderColor: 0xffffffff }, expectRelayout: false },
    { id: 'paint-only: overflow', patch: { overflow: 'hidden' }, expectRelayout: false },
    { id: 'paint-only: opacity', patch: { opacity: 0.5 }, expectRelayout: false },
    { id: 'paint-only: scale', patch: { scale: 1.05 }, expectRelayout: false },
    { id: 'paint-only: translateX', patch: { translateX: 16 }, expectRelayout: false },
    { id: 'paint-only: translateY', patch: { translateY: -8 }, expectRelayout: false },
    { id: 'paint-only: transitionMs', patch: { transitionMs: 200 }, expectRelayout: false },
    { id: 'paint-only: color', patch: { color: 0xaabbccff }, expectRelayout: false },
    { id: 'paint-only: textAlign', patch: { textAlign: 'center' }, expectRelayout: false },
    { id: 'layout-affecting: width', patch: { width: 320 }, expectRelayout: true },
    { id: 'layout-affecting: height', patch: { height: 120 }, expectRelayout: true },
    { id: 'layout-affecting: padding', patch: { padding: 16 }, expectRelayout: true },
    { id: 'layout-affecting: gap', patch: { gap: 24 }, expectRelayout: true },
    { id: 'layout-affecting: flexGrow', patch: { flexGrow: 2 }, expectRelayout: true },
    { id: 'layout-affecting: display', patch: { display: 'none' }, expectRelayout: true },
    { id: 'layout-affecting: left', patch: { left: 12 }, expectRelayout: true },
    { id: 'layout-affecting: fontSize', patch: { fontSize: 28 }, expectRelayout: true },
  ];

  it.each(DIRTY_KEY_CASES)('DirtyLayoutCache invalidation for $id', (tc) => {
    const backend = new CanvasBackend({ viewportWidth: 800, viewportHeight: 600 });
    backend.applyOps([
      [1, 1, { width: 200, height: 80 }],
      [7, 0, 1]
    ]);
    const before = backend.getSceneSnapshot().layoutPassCount;
    expect(before).toBe(1);

    backend.applyOps([[4, 1, tc.patch]]);
    const after = backend.getSceneSnapshot().layoutPassCount;
    expect(after).toBe(tc.expectRelayout ? 2 : 1);
  });
});
