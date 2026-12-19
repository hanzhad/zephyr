// @vitest-environment jsdom
import React, { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  MockCoreEngine,
  WebSocketTransport,
  parseTransportOptions,
  type WebSocketLike,
} from '@tvos/mock-core';
import type { CanvasHostBridge } from '@tvos/reconciler/canvas';
import type { CoreTransport, PreviewFrame } from '@tvos/protocol';
import { SimulatorApp } from '../src/SimulatorApp.js';
import {
  buildViewHref,
  mapKeyboardEventToCommand,
  parseSimulatorView,
} from '../src/keyboard.js';

(globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

interface DrawRecord {
  op: string;
  args: unknown[];
}

function createMock2dContext(records: DrawRecord[]): CanvasRenderingContext2D {
  const ctx: Record<string, unknown> = {
    globalAlpha: 1,
    fillStyle: '#000',
    strokeStyle: '#000',
    lineWidth: 1,
    font: '24px sans-serif',
    textBaseline: 'top',
    textAlign: 'left',
    save: () => records.push({ op: 'save', args: [] }),
    restore: () => records.push({ op: 'restore', args: [] }),
    clearRect: (x: number, y: number, w: number, h: number) =>
      records.push({ op: 'clearRect', args: [x, y, w, h] }),
    fillRect: (x: number, y: number, w: number, h: number) =>
      records.push({ op: 'fillRect', args: [x, y, w, h] }),
    beginPath: () => records.push({ op: 'beginPath', args: [] }),
    rect: (x: number, y: number, w: number, h: number) =>
      records.push({ op: 'rect', args: [x, y, w, h] }),
    moveTo: (x: number, y: number) => records.push({ op: 'moveTo', args: [x, y] }),
    lineTo: (x: number, y: number) => records.push({ op: 'lineTo', args: [x, y] }),
    arcTo: (x1: number, y1: number, x2: number, y2: number, r: number) =>
      records.push({ op: 'arcTo', args: [x1, y1, x2, y2, r] }),
    arc: (x: number, y: number, r: number, s: number, e: number) =>
      records.push({ op: 'arc', args: [x, y, r, s, e] }),
    closePath: () => records.push({ op: 'closePath', args: [] }),
    fill: () => records.push({ op: 'fill', args: [ctx.fillStyle] }),
    stroke: () => records.push({ op: 'stroke', args: [ctx.strokeStyle] }),
    clip: () => records.push({ op: 'clip', args: [] }),
    translate: (x: number, y: number) => records.push({ op: 'translate', args: [x, y] }),
    scale: (sx: number, sy: number) => records.push({ op: 'scale', args: [sx, sy] }),
    fillText: (text: string, x: number, y: number) =>
      records.push({ op: 'fillText', args: [text, x, y] }),
    drawImage: () => records.push({ op: 'drawImage', args: [] }),
    measureText: (text: string) => ({ width: text.length * 12 }),
  };
  return ctx as unknown as CanvasRenderingContext2D;
}

function byTestId(container: HTMLElement, id: string): HTMLElement {
  const el = container.querySelector<HTMLElement>(`[data-testid="${id}"]`);
  if (!el) {
    throw new Error(`Element [data-testid="${id}"] not found`);
  }
  return el;
}

function queryTestId(container: HTMLElement, id: string): HTMLElement | null {
  return container.querySelector<HTMLElement>(`[data-testid="${id}"]`);
}

function click(el: Element): void {
  act(() => {
    el.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
  });
}

describe('Simulator parsing & keyboard mapping', () => {
  it('selects demo mode by default and WebSocket mode when ?host= is set', () => {
    const def = parseTransportOptions('');
    expect(def.demo).toBe(true);
    expect(def.host).toBeUndefined();

    const demoExplicit = parseTransportOptions('?demo=1');
    expect(demoExplicit.demo).toBe(true);

    const live = parseTransportOptions('?host=192.168.1.14:8080');
    expect(live.demo).toBe(false);
    expect(live.host).toBe('192.168.1.14:8080');
  });

  it('parses ?view= and pathname view routes (/tv, /remote, split)', () => {
    expect(parseSimulatorView('/', '?demo=1')).toBe('split');
    expect(parseSimulatorView('/tv', '?demo=1')).toBe('tv');
    expect(parseSimulatorView('/remote/', '?demo=1')).toBe('remote');
    expect(parseSimulatorView('/', '?demo=1&view=tv')).toBe('tv');
    expect(parseSimulatorView('/', '?demo=1&view=remote')).toBe('remote');
    expect(buildViewHref('?host=192.168.1.14:8080', 'tv')).toBe(
      '?host=192.168.1.14%3A8080&view=tv'
    );
    expect(buildViewHref('?demo=1&view=tv', 'split')).toBe('?demo=1');
  });

  it('maps TV navigation keys and digits while ignoring editable inputs', () => {
    expect(mapKeyboardEventToCommand({ key: 'ArrowUp' })).toEqual({
      type: 'KEY_INPUT',
      key: 'UP',
      repeat: false,
    });
    expect(mapKeyboardEventToCommand({ key: 'ArrowDown' })).toEqual({
      type: 'KEY_INPUT',
      key: 'DOWN',
      repeat: false,
    });
    expect(mapKeyboardEventToCommand({ key: 'ArrowLeft' })).toEqual({
      type: 'KEY_INPUT',
      key: 'LEFT',
      repeat: false,
    });
    expect(mapKeyboardEventToCommand({ key: 'ArrowRight' })).toEqual({
      type: 'KEY_INPUT',
      key: 'RIGHT',
      repeat: false,
    });
    expect(mapKeyboardEventToCommand({ key: 'Enter' })).toEqual({
      type: 'KEY_INPUT',
      key: 'OK',
      repeat: false,
    });
    expect(mapKeyboardEventToCommand({ key: 'Escape' })).toEqual({
      type: 'KEY_INPUT',
      key: 'BACK',
      repeat: false,
    });
    expect(mapKeyboardEventToCommand({ key: 'Backspace' })).toEqual({
      type: 'KEY_INPUT',
      key: 'BACK',
      repeat: false,
    });
    expect(mapKeyboardEventToCommand({ key: ' ', code: 'Space' })).toEqual({
      type: 'KEY_INPUT',
      key: 'PLAY_PAUSE',
      repeat: false,
    });
    expect(mapKeyboardEventToCommand({ key: 'm' })).toEqual({
      type: 'KEY_INPUT',
      key: 'MUTE',
      repeat: false,
    });
    expect(mapKeyboardEventToCommand({ key: 'i' })).toEqual({
      type: 'KEY_INPUT',
      key: 'INFO',
      repeat: false,
    });
    expect(mapKeyboardEventToCommand({ key: 'Home' })).toEqual({
      type: 'KEY_INPUT',
      key: 'HOME',
      repeat: false,
    });
    expect(mapKeyboardEventToCommand({ key: 'PageUp' })).toEqual({
      type: 'KEY_INPUT',
      key: 'PREV',
      repeat: false,
    });
    expect(mapKeyboardEventToCommand({ key: 'PageDown' })).toEqual({
      type: 'KEY_INPUT',
      key: 'NEXT',
      repeat: false,
    });
    expect(mapKeyboardEventToCommand({ key: '7' })).toEqual({
      type: 'KEY_INPUT',
      key: '7',
      repeat: false,
    });

    const inputEl = document.createElement('input');
    const textareaEl = document.createElement('textarea');
    const selectEl = document.createElement('select');
    expect(mapKeyboardEventToCommand({ key: 'ArrowRight', target: inputEl })).toBeNull();
    expect(mapKeyboardEventToCommand({ key: 'Enter', target: textareaEl })).toBeNull();
    expect(mapKeyboardEventToCommand({ key: ' ', target: selectEl })).toBeNull();
  });
});

describe('SimulatorApp wiring', () => {
  let container: HTMLDivElement;
  let root: Root | null = null;
  let drawRecords: DrawRecord[];
  const createdSockets: Array<{ url: string; socket: WebSocketLike }> = [];

  beforeEach(() => {
    container = document.createElement('div');
    document.body.appendChild(container);
    drawRecords = [];
    createdSockets.length = 0;

    vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockImplementation(
      () => createMock2dContext(drawRecords)
    );
    vi.spyOn(HTMLCanvasElement.prototype, 'toBlob').mockImplementation(function (cb) {
      const fakeJpeg = new Uint8Array([0xff, 0xd8, 0xff, 0xe0, 0x01, 0x02, 0xff, 0xd9]);
      cb({
        arrayBuffer: async () => fakeJpeg.buffer.slice(0),
      } as Blob);
    });
  });

  afterEach(() => {
    vi.restoreAllMocks();
    if (root) {
      act(() => {
        root!.unmount();
      });
      root = null;
    }
    container.remove();
  });

  it('wires MockCoreEngine + CanvasHostBridge + TvShellApp + PhoneRemoteApp in ?demo=1 mode', async () => {
    const engine = new MockCoreEngine({ latencyMs: 0, autoStartTimers: false });
    let capturedBridge: CanvasHostBridge | null = null;
    let capturedTransport: CoreTransport | null = null;

    await act(async () => {
      root = createRoot(container);
      root.render(
        React.createElement(SimulatorApp, {
          search: '?demo=1',
          pathname: '/',
          transport: engine,
          onBridgeReady: ({ transport, canvasBridge }) => {
            capturedTransport = transport;
            capturedBridge = canvasBridge;
          },
        })
      );
      await new Promise((r) => setTimeout(r, 15));
    });

    expect(capturedTransport).toBe(engine);
    expect(capturedBridge).not.toBeNull();
    expect(byTestId(container, 'sim-mode-badge').textContent).toBe('DEMO');
    expect(byTestId(container, 'sim-conn-status').textContent).toContain('connected');

    const canvas = byTestId(container, 'tv-canvas') as HTMLCanvasElement;
    expect(canvas.width).toBe(1920);
    expect(canvas.height).toBe(1080);

    // TvShellApp flushed SceneOps into CanvasHostBridge
    const snapshot = capturedBridge!.getSceneSnapshot();
    const nodeCount = Object.keys(snapshot.nodes).length;
    expect(nodeCount).toBeGreaterThan(10);
    expect(drawRecords.some((r) => r.op === 'fillText')).toBe(true);

    // PhoneRemoteApp received WELCOME & displays active channel
    expect(byTestId(container, 'header-status-pill').textContent).toContain('Играет:');
    expect(byTestId(container, 'sim-drm-badge')).toBeTruthy();

    // Keyboard LRUD dispatches KEY_INPUT into MockCoreEngine -> TvShellApp
    const prevTexts = Object.values(snapshot.nodes)
      .filter((n) => n.type === 'text')
      .map((n) => n.text);

    act(() => {
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }));
    });
    act(() => {
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    });

    const nextSnapshot = capturedBridge!.getSceneSnapshot();
    const nextTexts = Object.values(nextSnapshot.nodes)
      .filter((n) => n.type === 'text')
      .map((n) => n.text);
    expect(nextTexts).not.toEqual(prevTexts);

    // 0x01 touchpad delta updates CanvasHostBridge cursor overlay
    const setCursorSpy = vi.spyOn(capturedBridge!, 'setCursorOverlay');
    act(() => {
      engine.sendTouchDelta({
        tap: false,
        phaseEnd: false,
        rightClick: false,
        scroll: false,
        dx: 42,
        dy: -18,
      });
    });
    expect(setCursorSpy).toHaveBeenCalledWith(
      expect.objectContaining({
        x: 1002,
        y: 522,
        visible: true,
      })
    );

    // 0x02 preview capture pulls strictly from CanvasHostBridge UI SceneGraph
    const previewFrames: PreviewFrame[] = [];
    engine.onPreviewFrame((frame) => previewFrames.push(frame));
    let captured: PreviewFrame | null = null;
    await act(async () => {
      captured = await engine.capturePreviewOnce();
    });
    expect(captured).not.toBeNull();
    expect(captured!.drmMasked).toBe(true);
    expect(captured!.jpeg.byteLength).toBeGreaterThan(4);
    expect(previewFrames).toHaveLength(1);

    // Simulate error button arms next txId fault and triggers COMMAND_ERROR in Phone Remote
    click(byTestId(container, 'sim-fault-btn'));
    expect(byTestId(container, 'sim-fault-btn').textContent).toContain('Armed');
    click(byTestId(container, 'compact-play-pause'));
    expect(byTestId(container, 'error-toast').textContent).toContain('Injected mock fault');

    // Language switch updates both TV Shell and Phone Remote
    click(byTestId(container, 'sim-lang-en'));
    expect(byTestId(container, 'header-status-pill').textContent).toContain('Playing:');

    engine.disconnect();
  });

  it('initializes WebSocketTransport cleanly in ?host=<addr> mode even when offline', async () => {
    class MockOfflineWebSocket implements WebSocketLike {
      readonly readyState = 0;
      binaryType = 'arraybuffer';
      onopen: ((event: unknown) => void) | null = null;
      onclose: ((event: { code?: number; reason?: string }) => void) | null = null;
      onerror: ((event: unknown) => void) | null = null;
      onmessage: ((event: { data: unknown }) => void) | null = null;
      constructor(url: string) {
        createdSockets.push({ url, socket: this });
      }
      send(): void {}
      close(): void {}
    }

    const wsTransport = new WebSocketTransport({
      host: '192.168.1.14:8080',
      WebSocketImpl: MockOfflineWebSocket,
      reconnectMinMs: 1000,
    });

    await act(async () => {
      root = createRoot(container);
      root.render(
        React.createElement(SimulatorApp, {
          search: '?host=192.168.1.14:8080',
          pathname: '/',
          transport: wsTransport,
        })
      );
      await new Promise((r) => setTimeout(r, 15));
    });

    expect(createdSockets).toHaveLength(1);
    expect(createdSockets[0].url).toBe('ws://192.168.1.14:8080/ws');
    expect(byTestId(container, 'sim-mode-badge').textContent).toBe('LIVE: 192.168.1.14:8080');
    expect(byTestId(container, 'sim-connection-banner')).toBeTruthy();

    // Simulate socket close -> enters reconnecting state without throwing
    act(() => {
      createdSockets[0].socket.onclose?.({ code: 1006 });
    });
    expect(byTestId(container, 'sim-conn-status').textContent).toContain('reconnecting');
    expect(byTestId(container, 'sim-connection-banner').textContent).toContain(
      'Reconnecting to ws://192.168.1.14:8080/ws'
    );

    wsTransport.disconnect();
  });

  it('supports single-pane ?view=tv and ?view=remote layouts', async () => {
    const engineTv = new MockCoreEngine({ latencyMs: 0, autoStartTimers: false });
    await act(async () => {
      root = createRoot(container);
      root.render(
        React.createElement(SimulatorApp, {
          search: '?demo=1&view=tv',
          pathname: '/tv',
          transport: engineTv,
        })
      );
      await new Promise((r) => setTimeout(r, 15));
    });
    expect(queryTestId(container, 'tv-canvas')).not.toBeNull();
    expect(queryTestId(container, 'phone-remote-app')).toBeNull();
    engineTv.disconnect();

    const engineRemote = new MockCoreEngine({ latencyMs: 0, autoStartTimers: false });
    await act(async () => {
      root!.render(
        React.createElement(SimulatorApp, {
          search: '?demo=1&view=remote',
          pathname: '/remote',
          transport: engineRemote,
        })
      );
      await new Promise((r) => setTimeout(r, 15));
    });
    expect(queryTestId(container, 'tv-canvas')).toBeNull();
    expect(queryTestId(container, 'phone-remote-app')).not.toBeNull();
    engineRemote.disconnect();
  });

  it('audits TV Settings (no Web Apps, 28-language picker) and PhoneRemote Watch/Settings grids in SimulatorApp', async () => {
    const engineTv = new MockCoreEngine({ latencyMs: 0, autoStartTimers: false });
    let capturedBridge: CanvasHostBridge | null = null;
    await act(async () => {
      root = createRoot(container);
      root.render(
        React.createElement(SimulatorApp, {
          search: '?demo=1&view=tv',
          pathname: '/tv',
          transport: engineTv,
          onBridgeReady: ({ canvasBridge }) => {
            capturedBridge = canvasBridge;
          },
        })
      );
      await new Promise((r) => setTimeout(r, 15));
    });

    // Home -> Right x3 to 4th tile (Settings) -> Enter
    for (const key of ['ArrowRight', 'ArrowRight', 'ArrowRight']) {
      act(() => {
        window.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true }));
      });
    }
    const beforeModalIds = new Set(
      Object.values(capturedBridge!.getSceneSnapshot().nodes).map((n) => n.id)
    );
    act(() => {
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    });
    const settingsModalTexts = Object.values(capturedBridge!.getSceneSnapshot().nodes)
      .filter((n) => !beforeModalIds.has(n.id) && n.type === 'text')
      .map((n) => n.text ?? '');
    expect(settingsModalTexts.some((txt) => txt.includes('Настройки'))).toBe(true);
    expect(
      settingsModalTexts.some((txt) => txt.includes('Веб-приложения') || txt.includes('Web Apps'))
    ).toBe(false);

    // Open 28-language picker
    act(() => {
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    });
    const langPickerTexts = Object.values(capturedBridge!.getSceneSnapshot().nodes)
      .filter((n) => !beforeModalIds.has(n.id) && n.type === 'text')
      .map((n) => n.text ?? '');
    expect(langPickerTexts.some((txt) => txt.includes('28'))).toBe(true);
    engineTv.disconnect();

    // PhoneRemote ?view=remote&demo=1 grids & Settings
    const engineRemote = new MockCoreEngine({ latencyMs: 0, autoStartTimers: false });
    await act(async () => {
      root!.render(
        React.createElement(SimulatorApp, {
          search: '?demo=1&view=remote',
          pathname: '/remote',
          transport: engineRemote,
        })
      );
      await new Promise((r) => setTimeout(r, 15));
    });

    expect(byTestId(container, 'sweettv-section-grid').className).toContain('pr-tab-grid--scroll');
    click(byTestId(container, 'source-youtube-btn'));
    expect(byTestId(container, 'yt-section-grid').className).toContain('pr-tab-grid--scroll');

    click(byTestId(container, 'nav-tab-settings'));
    const settingsTab = byTestId(container, 'settings-tab');
    expect(settingsTab.textContent).not.toContain('Web Apps');
    expect(settingsTab.textContent).not.toContain('Веб-приложения');
    click(byTestId(settingsTab, 'language-selector-trigger'));
    expect(settingsTab.querySelectorAll('[data-testid^="lang-btn-"]').length).toBe(28);
    engineRemote.disconnect();
  });
});
