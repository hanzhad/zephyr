import {
  decodeTouchDelta,
  encodePreviewFrame,
  type ClientCommand,
  type CoreEvent,
} from '@tvos/protocol';
import {
  DEFAULT_DEMO_ANCHOR_MS,
  MockCoreEngine,
  WebSocketTransport,
  createTransport,
  type WebSocketConstructor,
  type WebSocketLike,
} from '../src/index.js';
import {
  RunTransportContract,
  type TransportContractHarness,
} from './transport-contract.js';

/**
 * In-memory loopback WebSocket bridged to a MockCoreEngine instance.
 * Exercises the real JSON + binary 0x01/0x02 wire encoding/decoding seam of
 * WebSocketTransport with zero real sockets and zero timers.
 */
function createLoopbackWebSocketBridge(engine: MockCoreEngine): {
  WebSocketImpl: WebSocketConstructor;
  openLatest: () => void;
  closeAll: () => void;
} {
  let activeSocket: LoopbackSocket | null = null;
  let unsubEvents: (() => void) | null = null;
  let unsubPreview: (() => void) | null = null;

  class LoopbackSocket implements WebSocketLike {
    readonly url: string;
    readyState = 0; // CONNECTING
    binaryType = 'arraybuffer';
    onopen: ((event: unknown) => void) | null = null;
    onclose: ((event: { code?: number; reason?: string }) => void) | null = null;
    onerror: ((event: unknown) => void) | null = null;
    onmessage: ((event: { data: unknown }) => void) | null = null;

    constructor(url: string) {
      this.url = url;
      activeSocket = this;
    }

    open(): void {
      this.readyState = 1; // OPEN
      this.onopen?.({});

      unsubEvents?.();
      unsubPreview?.();

      unsubEvents = engine.onEvent((event: CoreEvent) => {
        if (this.readyState === 1) {
          this.onmessage?.({ data: JSON.stringify(event) });
        }
      });
      unsubPreview = engine.onPreviewFrame((frame) => {
        if (this.readyState === 1) {
          const encoded = encodePreviewFrame(frame);
          this.onmessage?.({ data: encoded.buffer.slice(encoded.byteOffset, encoded.byteOffset + encoded.byteLength) });
        }
      });

      engine.connect();
    }

    send(data: string | ArrayBuffer | Uint8Array): void {
      if (typeof data === 'string') {
        const cmd = JSON.parse(data) as ClientCommand;
        engine.sendCommand(cmd);
        return;
      }
      const bytes = data instanceof Uint8Array ? data : new Uint8Array(data);
      const touch = decodeTouchDelta(bytes);
      engine.sendTouchDelta(touch);
    }

    close(code?: number, reason?: string): void {
      this.readyState = 3; // CLOSED
      unsubEvents?.();
      unsubPreview?.();
      unsubEvents = null;
      unsubPreview = null;
      engine.disconnect();
      this.onclose?.({ code, reason });
    }
  }

  return {
    WebSocketImpl: LoopbackSocket,
    openLatest: () => {
      activeSocket?.open();
    },
    closeAll: () => {
      unsubEvents?.();
      unsubPreview?.();
      unsubEvents = null;
      unsubPreview = null;
      engine.disconnect();
    },
  };
}

// 1. Direct in-memory MockCoreEngine
RunTransportContract('MockCoreEngine', (): TransportContractHarness => {
  const anchorMs = DEFAULT_DEMO_ANCHOR_MS;
  const engine = new MockCoreEngine({
    nowMs: () => anchorMs,
    latencyMs: 0,
    autoStartTimers: false,
  });

  return {
    transport: engine,
    anchorMs,
    openConnection: () => {
      // MockCoreEngine.connect() is synchronous
    },
    triggerPreview: async (jpeg: Uint8Array) => {
      engine.setPreviewCapturer(() => jpeg);
      await engine.capturePreviewOnce();
    },
    close: () => {
      engine.disconnect();
    },
  };
});

// 2. WebSocketTransport over real JSON + binary 0x01/0x02 loopback bridge
RunTransportContract('WebSocketTransport (in-memory wire bridge)', (): TransportContractHarness => {
  const anchorMs = DEFAULT_DEMO_ANCHOR_MS;
  const engine = new MockCoreEngine({
    nowMs: () => anchorMs,
    latencyMs: 0,
    autoStartTimers: false,
  });
  const bridge = createLoopbackWebSocketBridge(engine);
  const transport = new WebSocketTransport({
    host: '127.0.0.1:8080',
    WebSocketImpl: bridge.WebSocketImpl,
  });

  return {
    transport,
    anchorMs,
    openConnection: () => {
      bridge.openLatest();
    },
    triggerPreview: async (jpeg: Uint8Array) => {
      engine.setPreviewCapturer(() => jpeg);
      await engine.capturePreviewOnce();
    },
    close: () => {
      transport.disconnect();
      bridge.closeAll();
    },
  };
});

// 3. createTransport factory adapter (demo vs host)
RunTransportContract('createTransport(?host=...) adapter', (): TransportContractHarness => {
  const anchorMs = DEFAULT_DEMO_ANCHOR_MS;
  const engine = new MockCoreEngine({
    nowMs: () => anchorMs,
    latencyMs: 0,
    autoStartTimers: false,
  });
  const bridge = createLoopbackWebSocketBridge(engine);
  const transport = createTransport({
    host: '127.0.0.1:8080',
    demo: false,
    WebSocketImpl: bridge.WebSocketImpl,
  });

  return {
    transport,
    anchorMs,
    openConnection: () => {
      bridge.openLatest();
    },
    triggerPreview: async (jpeg: Uint8Array) => {
      engine.setPreviewCapturer(() => jpeg);
      await engine.capturePreviewOnce();
    },
    close: () => {
      transport.disconnect();
      bridge.closeAll();
    },
  };
});
