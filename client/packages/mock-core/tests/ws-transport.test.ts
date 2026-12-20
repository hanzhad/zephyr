import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  OPCODE_UI_PREVIEW_JPEG,
  encodePreviewFrame,
  decodeTouchDelta,
  type ClientCommand,
  type CoreEvent,
  type PreviewFrame,
  type TransportConnectionState,
} from '@tvos/protocol';
import {
  MockCoreEngine,
  WebSocketTransport,
  buildWebSocketUrl,
  createTransport,
  parseTransportOptions,
  type WebSocketLike,
} from '../src/index.js';

class MockWebSocket implements WebSocketLike {
  static instances: MockWebSocket[] = [];

  readonly url: string;
  readyState = 0; // CONNECTING
  binaryType = 'blob';
  onopen: ((event: unknown) => void) | null = null;
  onclose: ((event: { code?: number; reason?: string }) => void) | null = null;
  onerror: ((event: unknown) => void) | null = null;
  onmessage: ((event: { data: unknown }) => void) | null = null;
  sent: Array<string | ArrayBuffer | Uint8Array> = [];

  constructor(url: string) {
    this.url = url;
    MockWebSocket.instances.push(this);
  }

  send(data: string | ArrayBuffer | Uint8Array): void {
    this.sent.push(data);
  }

  close(code?: number, reason?: string): void {
    this.readyState = 3; // CLOSED
    this.onclose?.({ code, reason });
  }

  simulateOpen(): void {
    this.readyState = 1; // OPEN
    this.onopen?.({});
  }

  simulateMessage(data: unknown): void {
    this.onmessage?.({ data });
  }

  simulateDrop(code = 1006): void {
    this.readyState = 3;
    this.onclose?.({ code, reason: 'drop' });
  }
}

describe('parseTransportOptions & createTransport', () => {
  it('selects MockCoreEngine by default or with ?demo=1 and WebSocketTransport with ?host=', () => {
    expect(parseTransportOptions('')).toEqual({ host: undefined, demo: true });
    expect(parseTransportOptions('?demo=1')).toEqual({
      host: undefined,
      demo: true,
    });
    expect(parseTransportOptions('?host=192.168.2.2:8080&lang=uk')).toEqual({
      host: '192.168.2.2:8080',
      demo: false,
      lang: 'uk',
    });

    const demoTransport = createTransport(parseTransportOptions('?demo=1'));
    expect(demoTransport).toBeInstanceOf(MockCoreEngine);

    const hostOpts = parseTransportOptions('?host=192.168.2.2:8080');
    const wsTransport = createTransport({
      ...hostOpts,
      WebSocketImpl: MockWebSocket,
    });
    expect(wsTransport).toBeInstanceOf(WebSocketTransport);
  });

  it('builds ws:// and wss:// URLs cleanly', () => {
    expect(buildWebSocketUrl('192.168.2.2:8080')).toBe(
      'ws://192.168.2.2:8080/ws'
    );
    expect(
      buildWebSocketUrl('mediastick.local', { locationProtocol: 'https:' })
    ).toBe('wss://mediastick.local/ws');
    expect(buildWebSocketUrl('wss://tv.example.com:9443')).toBe(
      'wss://tv.example.com:9443/ws'
    );
    expect(buildWebSocketUrl('https://tv.example.com/custom')).toBe(
      'wss://tv.example.com/custom'
    );
  });
});

describe('WebSocketTransport', () => {
  beforeEach(() => {
    MockWebSocket.instances = [];
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it('sends JSON ClientCommand and 0x01 binary frames, and decodes JSON CoreEvent and 0x02 PreviewFrame', () => {
    const transport = new WebSocketTransport({
      host: '127.0.0.1:8080',
      WebSocketImpl: MockWebSocket,
    });

    const events: CoreEvent[] = [];
    const frames: PreviewFrame[] = [];
    const states: TransportConnectionState[] = [];
    transport.onEvent((e) => events.push(e));
    transport.onPreviewFrame((f) => frames.push(f));
    transport.onConnectionState((s) => states.push(s));

    transport.connect();
    const ws = MockWebSocket.instances[0];
    expect(ws.url).toBe('ws://127.0.0.1:8080/ws');
    expect(ws.binaryType).toBe('arraybuffer');

    // Command sent before open is queued and flushed on open
    transport.sendCommand({ type: 'SET_PAUSED', txId: 1, paused: true });
    expect(ws.sent).toHaveLength(0);

    ws.simulateOpen();
    expect(states).toEqual(['connecting', 'connected']);
    expect(ws.sent).toHaveLength(1);
    expect(JSON.parse(ws.sent[0] as string)).toEqual({
      type: 'SET_PAUSED',
      txId: 1,
      paused: true,
    });

    // Binary 0x01 touch delta
    transport.sendTouchDelta({
      tap: true,
      phaseEnd: true,
      rightClick: false,
      scroll: false,
      dx: -12,
      dy: 25,
    });
    const sentBinary = ws.sent[1] as Uint8Array;
    expect(sentBinary).toBeInstanceOf(Uint8Array);
    expect(sentBinary.byteLength).toBe(6);
    expect(decodeTouchDelta(sentBinary)).toEqual({
      tap: true,
      phaseEnd: true,
      rightClick: false,
      scroll: false,
      dx: -12,
      dy: 25,
    });

    // Incoming JSON CoreEvent
    ws.simulateMessage(
      JSON.stringify({
        type: 'CAST_STATE',
        cast: { owner: 'airplay', deviceName: 'iPhone', sinceMs: 1234 },
      })
    );
    expect(events).toHaveLength(1);
    expect(events[0]).toEqual({
      type: 'CAST_STATE',
      cast: { owner: 'airplay', deviceName: 'iPhone', sinceMs: 1234 },
    });

    // Incoming binary 0x02 PreviewFrame
    const jpeg = new Uint8Array([0xff, 0xd8, 0x01, 0x02, 0xff, 0xd9]);
    const encodedPreview = encodePreviewFrame({
      drmMasked: true,
      timestampMs: 9999,
      jpeg,
    });
    ws.simulateMessage(encodedPreview.buffer);
    expect(frames).toHaveLength(1);
    expect(frames[0].drmMasked).toBe(true);
    expect(frames[0].timestampMs).toBe(9999);
    expect(frames[0].jpeg).toEqual(jpeg);

    transport.disconnect();
    expect(transport.getConnectionState()).toBe('disconnected');
  });

  it('reconnects with exponential backoff 500ms -> 5000ms and resumes immediately on visibilitychange', () => {
    const listeners = new Map<string, Set<() => void>>();
    const docMock = {
      visibilityState: 'hidden',
      addEventListener: (type: string, fn: () => void) => {
        if (!listeners.has(type)) listeners.set(type, new Set());
        listeners.get(type)!.add(fn);
      },
      removeEventListener: (type: string, fn: () => void) => {
        listeners.get(type)?.delete(fn);
      },
    };
    vi.stubGlobal('document', docMock);

    const transport = new WebSocketTransport({
      host: '127.0.0.1:8080',
      reconnectMinMs: 500,
      reconnectMaxMs: 5000,
      WebSocketImpl: MockWebSocket,
    });

    const states: TransportConnectionState[] = [];
    transport.onConnectionState((s) => states.push(s));

    transport.connect();
    MockWebSocket.instances[0].simulateOpen();
    expect(transport.getConnectionState()).toBe('connected');

    // Attempt 0 drop -> 500ms
    MockWebSocket.instances[0].simulateDrop();
    expect(transport.getConnectionState()).toBe('reconnecting');
    vi.advanceTimersByTime(499);
    expect(MockWebSocket.instances).toHaveLength(1);
    vi.advanceTimersByTime(1);
    expect(MockWebSocket.instances).toHaveLength(2);

    // Attempt 1 drop -> 1000ms
    MockWebSocket.instances[1].simulateDrop();
    vi.advanceTimersByTime(999);
    expect(MockWebSocket.instances).toHaveLength(2);
    vi.advanceTimersByTime(1);
    expect(MockWebSocket.instances).toHaveLength(3);

    // Attempt 2 drop -> 2000ms
    MockWebSocket.instances[2].simulateDrop();
    vi.advanceTimersByTime(2000);
    expect(MockWebSocket.instances).toHaveLength(4);

    // Attempt 3 drop -> 4000ms
    MockWebSocket.instances[3].simulateDrop();
    vi.advanceTimersByTime(4000);
    expect(MockWebSocket.instances).toHaveLength(5);

    // Attempt 4 drop -> capped at 5000ms
    MockWebSocket.instances[4].simulateDrop();
    vi.advanceTimersByTime(4999);
    expect(MockWebSocket.instances).toHaveLength(5);
    vi.advanceTimersByTime(1);
    expect(MockWebSocket.instances).toHaveLength(6);

    // Drop again, then fire visibilitychange -> visible for immediate reconnect
    MockWebSocket.instances[5].simulateDrop();
    docMock.visibilityState = 'visible';
    for (const fn of listeners.get('visibilitychange') ?? []) {
      fn();
    }
    expect(MockWebSocket.instances).toHaveLength(7);

    MockWebSocket.instances[6].simulateOpen();
    expect(transport.getConnectionState()).toBe('connected');

    transport.disconnect();
    expect(listeners.get('visibilitychange')?.size ?? 0).toBe(0);
  });

  const HOSTILE_JSON_CASES = [
    { id: 'empty string', payload: '' },
    { id: 'truncated JSON object', payload: '{"type":"CAST_STATE","cast":{' },
    { id: 'UTF-8 BOM prefixed JSON', payload: '\uFEFF{"type":"CAST_STATE","cast":{"owner":"shell","sinceMs":0}}' },
    { id: 'JSON null primitive', payload: 'null' },
    { id: 'JSON number primitive', payload: '42' },
    { id: 'JSON string primitive', payload: '"CAST_STATE"' },
    { id: 'JSON array', payload: '[{"type":"CAST_STATE"}]' },
    { id: 'JSON object missing type', payload: '{"cast":{"owner":"shell"}}' },
    { id: 'JSON object with numeric type', payload: '{"type":123}' },
    { id: 'JSON object with null type', payload: '{"type":null}' },
  ] as const;

  it.each(HOSTILE_JSON_CASES)('ignores hostile JSON frame ($id) without dropping connection or blocking later events', (tc) => {
    const transport = new WebSocketTransport({
      host: '127.0.0.1:8080',
      WebSocketImpl: MockWebSocket,
    });
    const events: CoreEvent[] = [];
    transport.onEvent((e) => events.push(e));

    transport.connect();
    const ws = MockWebSocket.instances[0];
    ws.simulateOpen();

    expect(() => ws.simulateMessage(tc.payload)).not.toThrow();
    expect(events).toHaveLength(0);
    expect(transport.getConnectionState()).toBe('connected');

    // Subsequent valid frame still delivers cleanly
    ws.simulateMessage(
      JSON.stringify({
        type: 'CAST_STATE',
        cast: { owner: 'shell', sinceMs: 55 },
      })
    );
    expect(events).toEqual([
      { type: 'CAST_STATE', cast: { owner: 'shell', sinceMs: 55 } },
    ]);

    transport.disconnect();
  });

  const HOSTILE_BINARY_CASES = [
    { id: '0-byte ArrayBuffer', bytes: new Uint8Array(0) },
    { id: '1-byte truncated 0x02 header', bytes: new Uint8Array([OPCODE_UI_PREVIEW_JPEG]) },
    { id: '2-byte truncated 0x02 header', bytes: new Uint8Array([OPCODE_UI_PREVIEW_JPEG, 0]) },
    { id: '3-byte truncated 0x02 header', bytes: new Uint8Array([OPCODE_UI_PREVIEW_JPEG, 1, 0]) },
    { id: '4-byte truncated 0x02 header', bytes: new Uint8Array([OPCODE_UI_PREVIEW_JPEG, 1, 0, 0]) },
    { id: '5-byte truncated 0x02 header (L-1)', bytes: new Uint8Array([OPCODE_UI_PREVIEW_JPEG, 1, 0, 0, 0]) },
    { id: '6-byte header with empty JPEG payload (L)', bytes: new Uint8Array([OPCODE_UI_PREVIEW_JPEG, 1, 0, 0, 0, 1]) },
    { id: 'unknown opcode 0x00', bytes: new Uint8Array([0x00, 0, 0, 0, 0, 1, 0xff]) },
    { id: 'client-only opcode 0x01', bytes: new Uint8Array([0x01, 0, 0, 0, 0, 0]) },
    { id: 'unknown opcode 0x03', bytes: new Uint8Array([0x03, 0, 0, 0, 0, 1, 0xff]) },
    { id: 'unknown opcode 0xff', bytes: new Uint8Array([0xff, 1, 2, 3, 4, 5, 6]) },
  ] as const;

  it.each(HOSTILE_BINARY_CASES)('ignores hostile/truncated binary frame ($id) and preserves stream integrity', (tc) => {
    const transport = new WebSocketTransport({
      host: '127.0.0.1:8080',
      WebSocketImpl: MockWebSocket,
    });
    const frames: PreviewFrame[] = [];
    transport.onPreviewFrame((f) => frames.push(f));

    transport.connect();
    const ws = MockWebSocket.instances[0];
    ws.simulateOpen();

    expect(() => ws.simulateMessage(tc.bytes.buffer.slice(0))).not.toThrow();
    expect(() => ws.simulateMessage(tc.bytes)).not.toThrow();
    expect(frames).toHaveLength(0);
    expect(transport.getConnectionState()).toBe('connected');

    // Valid L=6 header + 2-byte JPEG still decodes after hostile input
    const valid = encodePreviewFrame({
      drmMasked: false,
      timestampMs: 777,
      jpeg: new Uint8Array([0xff, 0xd8]),
    });
    ws.simulateMessage(valid);
    expect(frames).toHaveLength(1);
    expect(frames[0]).toEqual({
      drmMasked: false,
      timestampMs: 777,
      jpeg: new Uint8Array([0xff, 0xd8]),
    });

    transport.disconnect();
  });

  it('decodes Uint8Array view with non-zero byteOffset at exact 7-byte (L+1) minimum valid preview frame', () => {
    const transport = new WebSocketTransport({
      host: '127.0.0.1:8080',
      WebSocketImpl: MockWebSocket,
    });
    const frames: PreviewFrame[] = [];
    transport.onPreviewFrame((f) => frames.push(f));

    transport.connect();
    const ws = MockWebSocket.instances[0];
    ws.simulateOpen();

    // Minimum valid 7-byte frame (6-byte header + 1-byte jpeg) embedded inside a larger buffer at offset 4
    const encoded = encodePreviewFrame({
      drmMasked: true,
      timestampMs: 1024,
      jpeg: new Uint8Array([0xff]),
    });
    expect(encoded.byteLength).toBe(7);
    const padded = new Uint8Array(16);
    padded.fill(0xaa);
    padded.set(encoded, 4);
    const view = padded.subarray(4, 4 + encoded.byteLength);

    ws.simulateMessage(view);
    expect(frames).toHaveLength(1);
    expect(frames[0]).toEqual({
      drmMasked: true,
      timestampMs: 1024,
      jpeg: new Uint8Array([0xff]),
    });

    transport.disconnect();
  });

  const QUEUE_CASES = [
    { id: 'L-1 (31 queued commands)', count: 31, wantLength: 31, wantFirstTxId: 1, wantLastTxId: 31 },
    { id: 'L (32 queued commands exact cap)', count: 32, wantLength: 32, wantFirstTxId: 1, wantLastTxId: 32 },
    { id: 'L+1 (33 queued commands evicts oldest)', count: 33, wantLength: 32, wantFirstTxId: 2, wantLastTxId: 33 },
    { id: 'burst (40 queued commands keeps newest 32 FIFO)', count: 40, wantLength: 32, wantFirstTxId: 9, wantLastTxId: 40 },
  ] as const;

  it.each(QUEUE_CASES)('backpressure command queue boundary: $id', (tc) => {
    const transport = new WebSocketTransport({
      host: '127.0.0.1:8080',
      WebSocketImpl: MockWebSocket,
    });

    transport.connect();
    const ws = MockWebSocket.instances[0];
    // Socket is still CONNECTING (readyState = 0)
    for (let i = 1; i <= tc.count; i += 1) {
      transport.sendCommand({ type: 'SET_PAUSED', txId: i, paused: i % 2 === 0 });
    }
    // Touch deltas while disconnected/connecting are dropped, not queued
    transport.sendTouchDelta({
      tap: true,
      phaseEnd: true,
      rightClick: false,
      scroll: false,
      dx: 10,
      dy: -5,
    });
    expect(ws.sent).toHaveLength(0);

    ws.simulateOpen();
    expect(ws.sent).toHaveLength(tc.wantLength);
    const decoded = ws.sent.map((raw) => JSON.parse(raw as string) as Extract<ClientCommand, { type: 'SET_PAUSED' }>);
    expect(decoded[0].txId).toBe(tc.wantFirstTxId);
    expect(decoded[decoded.length - 1].txId).toBe(tc.wantLastTxId);
    // Strict FIFO monotonicity
    for (let i = 1; i < decoded.length; i += 1) {
      expect(decoded[i].txId).toBe(decoded[i - 1].txId + 1);
    }

    transport.disconnect();
  });

  it('handles multi-tick disconnect/reconnect transitions, timer cancellation, backoff reset, and stale socket isolation', () => {
    const transport = new WebSocketTransport({
      host: '127.0.0.1:8080',
      reconnectMinMs: 10, // clamped to 50ms floor
      reconnectMaxMs: 20, // clamped to reconnectMinMs (50ms)
      WebSocketImpl: MockWebSocket,
    });

    const states: TransportConnectionState[] = [];
    const events: CoreEvent[] = [];
    transport.onConnectionState((s) => states.push(s));
    transport.onEvent((e) => events.push(e));

    // Commands sent before connect (manuallyDisconnected = true) are ignored
    transport.sendCommand({ type: 'SET_PAUSED', txId: 99, paused: true });

    transport.connect();
    // Idempotent connect() while CONNECTING does not open a second socket
    transport.connect();
    expect(MockWebSocket.instances).toHaveLength(1);

    const ws1 = MockWebSocket.instances[0];
    ws1.simulateOpen();
    expect(ws1.sent).toHaveLength(0); // pre-connect command was not queued
    // Idempotent connect() while OPEN does not open a second socket
    transport.connect();
    expect(MockWebSocket.instances).toHaveLength(1);

    // Tick 1: error + drop -> reconnecting, clamped 50ms backoff
    ws1.onerror?.(new Error('reset'));
    ws1.simulateDrop(1006);
    expect(transport.getConnectionState()).toBe('reconnecting');
    // Queue a command while reconnecting
    transport.sendCommand({ type: 'SET_VOLUME', txId: 10, volume: 55 });

    vi.advanceTimersByTime(49);
    expect(MockWebSocket.instances).toHaveLength(1);
    vi.advanceTimersByTime(1);
    expect(MockWebSocket.instances).toHaveLength(2);

    // Stale events on ws1 are ignored
    ws1.simulateMessage(JSON.stringify({ type: 'CAST_STATE', cast: { owner: 'airplay', sinceMs: 1 } }));
    expect(events).toHaveLength(0);

    // Tick 2: ws2 opens -> flushes queued command & resets backoff
    const ws2 = MockWebSocket.instances[1];
    ws2.simulateOpen();
    expect(ws2.sent).toHaveLength(1);
    expect(JSON.parse(ws2.sent[0] as string)).toEqual({ type: 'SET_VOLUME', txId: 10, volume: 55 });

    // Tick 3: drop again -> disconnect during pending reconnect cancels timer and clears queue
    ws2.simulateDrop(1006);
    transport.sendCommand({ type: 'SET_VOLUME', txId: 11, volume: 80 });
    expect(transport.getConnectionState()).toBe('reconnecting');

    transport.disconnect();
    expect(transport.getConnectionState()).toBe('disconnected');

    // Advancing fake timers well past max backoff spawns 0 new sockets
    vi.advanceTimersByTime(60_000);
    expect(MockWebSocket.instances).toHaveLength(2);

    // Reconnecting manually starts clean with empty queue
    transport.connect();
    expect(MockWebSocket.instances).toHaveLength(3);
    const ws3 = MockWebSocket.instances[2];
    ws3.simulateOpen();
    expect(ws3.sent).toHaveLength(0);

    // Swallows socket.close() exceptions during teardown
    ws3.close = () => {
      throw new Error('already closed');
    };
    expect(() => transport.disconnect()).not.toThrow();
    expect(transport.getConnectionState()).toBe('disconnected');
    expect(states).toEqual([
      'connecting',
      'connected',
      'reconnecting',
      'connected',
      'reconnecting',
      'disconnected',
      'connecting',
      'connected',
      'disconnected',
    ]);
  });

  it('throws cleanly when no WebSocket implementation is available', () => {
    vi.stubGlobal('WebSocket', undefined);
    const transport = new WebSocketTransport({ host: '127.0.0.1:8080' });
    expect(() => transport.connect()).toThrow('WebSocket implementation is unavailable');
    expect(transport.getConnectionState()).toBe('disconnected');
  });
});
