import { createElement } from 'react';
import { describe, expect, it } from 'vitest';
import {
  Image,
  Text,
  View,
  mountTvApp,
  tvReconciler,
  type SceneOp,
  type TvOsHostBridge
} from '../src/index.js';
import {
  getQuickJsHostBridge,
  mountQuickJsTvApp
} from '../src/quickjs.js';

function createRecordingBridge(): {
  bridge: TvOsHostBridge;
  batches: SceneOp[][];
  allOps: () => SceneOp[];
} {
  const batches: SceneOp[][] = [];
  const bridge: TvOsHostBridge = {
    flushOps(ops: SceneOp[]) {
      batches.push(ops);
    },
    sendCommand() {},
    onEvent() {
      return () => {};
    }
  };
  return {
    bridge,
    batches,
    allOps: () => batches.flat()
  };
}

describe('tvOS React reconciler', () => {
  it('batches all SceneOps of a commit into a single flushOps call', () => {
    const { bridge, batches } = createRecordingBridge();
    const app = mountTvApp(
      createElement(
        View,
        { style: { width: 1920, height: 1080, flexDirection: 'row' } },
        createElement(View, { style: { width: 280 } }),
        createElement(Text, { maxLines: 1 }, 'Home'),
        createElement(Image, { src: 'cache://logo/stb', style: { width: 160, height: 90 } })
      ),
      bridge
    );

    expect(batches).toHaveLength(1);
    const ops = batches[0];
    expect(ops.some((op) => op[0] === 1)).toBe(true);
    expect(ops.some((op) => op[0] === 2)).toBe(true);
    expect(ops.some((op) => op[0] === 3)).toBe(true);
    expect(ops.filter((op) => op[0] === 7).length).toBe(4);

    app.unmount();
  });

  it('emits all 10 SceneOp opcodes and shallowly diffs style patches', () => {
    const { bridge, batches, allOps } = createRecordingBridge();
    const app = mountTvApp(
      createElement(
        View,
        { style: { width: 400, backgroundColor: 0x0e1117ff } },
        createElement(Text, { key: 't', maxLines: 2, style: { fontSize: 26 } }, 'Title'),
        createElement(Image, { key: 'i', src: 'cache://poster/a', style: { width: 100, height: 150 } })
      ),
      bridge
    );

    expect(batches).toHaveLength(1);
    const initialOps = batches[0];
    const createView = initialOps.find((op) => op[0] === 1)!;
    const createText = initialOps.find((op) => op[0] === 2)!;
    const createImage = initialOps.find((op) => op[0] === 3)!;
    expect(createView).toBeDefined();
    expect(createText).toEqual([2, createText[1], 'Title', { fontSize: 26 }, 2]);
    expect(createImage).toEqual([3, createImage[1], 'cache://poster/a', { width: 100, height: 150 }]);

    // Update: shallow style diff (op 4), text update (op 5), image update (op 6), and insertBefore (op 8)
    app.update(
      createElement(
        View,
        { style: { width: 400, backgroundColor: 0x1a202cff, borderRadius: 12 } },
        createElement(View, { key: 'inserted', style: { width: 50 } }),
        createElement(Text, { key: 't', maxLines: 2, style: { fontSize: 26 } }, 'Updated'),
        createElement(Image, { key: 'i', src: 'cache://poster/b', style: { width: 100, height: 150 } })
      )
    );

    expect(batches).toHaveLength(2);
    const updateBatch = batches[1];
    expect(updateBatch).toContainEqual([
      4,
      createView[1],
      { backgroundColor: 0x1a202cff, borderRadius: 12 }
    ]);
    expect(updateBatch).toContainEqual([5, createText[1], 'Updated']);
    expect(updateBatch).toContainEqual([6, createImage[1], 'cache://poster/b']);
    expect(updateBatch.some((op) => op[0] === 8)).toBe(true);

    // Unmount emits REMOVE_CHILD (9) and DESTROY_NODE (10)
    app.unmount();
    const ops = allOps();
    const opcodes = new Set(ops.map((op) => op[0]));
    for (let code = 1; code <= 10; code += 1) {
      expect(opcodes.has(code as SceneOp[0])).toBe(true);
    }
  });

  it('preserves live nodes on keyed reorder and emits DESTROY_NODE only via detachDeletedInstance', async () => {
    const { bridge, batches } = createRecordingBridge();
    const renderItems = (keys: string[]) =>
      createElement(
        View,
        { style: { flexDirection: 'row' } },
        ...keys.map((k) =>
          createElement(
            View,
            { key: k, style: { width: 100 } },
            createElement(Text, { maxLines: 1 }, k)
          )
        )
      );

    const app = mountTvApp(renderItems(['a', 'b', 'c']), bridge);
    expect(batches).toHaveLength(1);
    const createdViews = batches[0].filter((op) => op[0] === 1);
    expect(createdViews).toHaveLength(4); // root view + 3 item views

    // Reorder ['a', 'b', 'c'] -> ['c', 'a', 'b']
    app.update(renderItems(['c', 'a', 'b']));
    expect(batches).toHaveLength(2);
    const reorderOps = batches[1];
    // No new nodes created, no nodes destroyed!
    expect(reorderOps.some((op) => op[0] === 1)).toBe(false);
    expect(reorderOps.some((op) => op[0] === 10)).toBe(false);
    expect(reorderOps.some((op) => op[0] === 8 || op[0] === 7)).toBe(true);

    // Remove item 'b' permanently
    app.update(renderItems(['c', 'a']));
    expect(batches).toHaveLength(3);
    const deleteCommitOps = batches[2];
    // removeChild emits ONLY REMOVE_CHILD (9), never DESTROY_NODE (10)
    expect(deleteCommitOps.some((op) => op[0] === 9)).toBe(true);
    expect(deleteCommitOps.some((op) => op[0] === 10)).toBe(false);

    // Passive effects / detachDeletedInstance emits DESTROY_NODE (10) for 'b' and its child Text
    tvReconciler.flushPassiveEffects();
    await Promise.resolve();
    expect(batches).toHaveLength(4);
    const destroyOps = batches[3];
    expect(destroyOps.every((op) => op[0] === 10)).toBe(true);
    expect(destroyOps).toHaveLength(2);

    app.unmount();
  });

  it('handles keyed reorder + simultaneous text update + style transition in a single flushOps batch', async () => {
    const { bridge, batches } = createRecordingBridge();
    const renderItems = (items: Array<{ id: string; label: string; active: boolean }>) =>
      createElement(
        View,
        { style: { flexDirection: 'row', width: 1920, height: 400 } },
        ...items.map((item) =>
          createElement(
            View,
            {
              key: item.id,
              style: {
                width: 300,
                opacity: item.active ? 1 : 0.92,
                scale: item.active ? 1.05 : 1,
                transitionMs: 140,
              },
            },
            createElement(Text, { maxLines: 1, style: { fontSize: 26 } }, item.label)
          )
        )
      );

    const app = mountTvApp(
      renderItems([
        { id: 'k1', label: 'Item 1', active: true },
        { id: 'k2', label: 'Item 2', active: false },
        { id: 'k3', label: 'Item 3', active: false },
      ]),
      bridge
    );
    expect(batches).toHaveLength(1);

    // Simultaneous keyed reorder + text updates + style transition in one commit
    app.update(
      renderItems([
        { id: 'k3', label: 'Item 3 Focused', active: true },
        { id: 'k1', label: 'Item 1 Blurred', active: false },
        { id: 'k2', label: 'Item 2', active: false },
      ])
    );

    expect(batches).toHaveLength(2);
    const commitOps = batches[1];
    expect(commitOps.some((op) => op[0] === 1 || op[0] === 2)).toBe(false);
    expect(commitOps.some((op) => op[0] === 10)).toBe(false);
    expect(commitOps.filter((op) => op[0] === 4)).toHaveLength(2);
    expect(commitOps.filter((op) => op[0] === 5)).toHaveLength(2);
    expect(commitOps.some((op) => op[0] === 8 || op[0] === 7)).toBe(true);

    // Unmount k2 simultaneously while updating k3
    app.update(
      renderItems([
        { id: 'k3', label: 'Item 3 Final', active: false },
        { id: 'k1', label: 'Item 1 Focused', active: true },
      ])
    );
    expect(batches).toHaveLength(3);
    expect(batches[2].some((op) => op[0] === 9)).toBe(true);
    expect(batches[2].some((op) => op[0] === 10)).toBe(false);

    tvReconciler.flushPassiveEffects();
    await Promise.resolve();
    expect(batches).toHaveLength(4);
    expect(batches[3]).toHaveLength(2);
    expect(batches[3].every((op) => op[0] === 10)).toBe(true);

    app.unmount();
  });

  it('concatenates <Text>{a} · {b}</Text> text-leaf children without emitting leaf SceneOps', () => {
    const { bridge, batches } = createRecordingBridge();
    const renderLabel = (a: string, b: string | number, extra?: string) =>
      createElement(
        Text,
        { maxLines: 1, style: { fontSize: 24 } },
        a,
        ' · ',
        b,
        extra ? ` · ${extra}` : null
      );

    const app = mountTvApp(renderLabel('СТБ HD', 12), bridge);
    expect(batches).toHaveLength(1);
    expect(batches[0]).toEqual([
      [2, 1, 'СТБ HD · 12', { fontSize: 24 }, 1],
      [7, 0, 1]
    ]);

    // commitTextUpdate updates joined text
    app.update(renderLabel('1+1', 42));
    expect(batches).toHaveLength(2);
    expect(batches[1]).toEqual([[5, 1, '1+1 · 42']]);

    // Appending & removing a text-leaf child emits UPDATE_TEXT (5)
    app.update(renderLabel('1+1', 42, 'HD'));
    expect(batches).toHaveLength(3);
    expect(batches[2]).toEqual([[5, 1, '1+1 · 42 · HD']]);

    app.update(renderLabel('1+1', 42));
    expect(batches).toHaveLength(4);
    expect(batches[3]).toEqual([[5, 1, '1+1 · 42']]);

    app.unmount();
  });

  it('provides QuickJS host bridge helper with explicit missing error and DOM-less mount', () => {
    const prev = (globalThis as { __TVOS_HOST__?: TvOsHostBridge }).__TVOS_HOST__;
    try {
      delete (globalThis as { __TVOS_HOST__?: TvOsHostBridge }).__TVOS_HOST__;
      expect(() => getQuickJsHostBridge()).toThrow(/__TVOS_HOST__/);

      const { bridge, batches } = createRecordingBridge();
      (globalThis as { __TVOS_HOST__?: TvOsHostBridge }).__TVOS_HOST__ = bridge;
      const app = mountQuickJsTvApp(
        createElement(View, null, createElement(Text, { maxLines: 1 }, 'QuickJS OK'))
      );
      expect(batches).toHaveLength(1);
      expect(batches[0].some((op) => op[0] === 2 && op[2] === 'QuickJS OK')).toBe(true);
      app.unmount();
    } finally {
      if (prev === undefined) {
        delete (globalThis as { __TVOS_HOST__?: TvOsHostBridge }).__TVOS_HOST__;
      } else {
        (globalThis as { __TVOS_HOST__?: TvOsHostBridge }).__TVOS_HOST__ = prev;
      }
    }
  });
});
