import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  encodePreviewFrame,
  decodeTouchDelta,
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
});
