import { describe, expect, it } from 'vitest';
import {
  DirtyLayoutCache,
  computeLayout,
  type LayoutNodeInput
} from '../src/layout.js';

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
