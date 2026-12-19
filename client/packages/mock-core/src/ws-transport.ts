import {
  OPCODE_UI_PREVIEW_JPEG,
  decodePreviewFrame,
  encodeTouchDelta,
  type ClientCommand,
  type CoreEvent,
  type CoreTransport,
  type PreviewFrame,
  type TouchDeltaFrame,
  type TransportConnectionState,
} from '@tvos/protocol';

export interface WebSocketLike {
  readonly readyState: number;
  binaryType?: string;
  onopen: ((event: unknown) => void) | null;
  onclose: ((event: { code?: number; reason?: string }) => void) | null;
  onerror: ((event: unknown) => void) | null;
  onmessage: ((event: { data: unknown }) => void) | null;
  send(data: string | ArrayBuffer | Uint8Array): void;
  close(code?: number, reason?: string): void;
}

export type WebSocketConstructor = new (url: string) => WebSocketLike;

export interface WebSocketTransportOptions {
  host: string;
  protocol?: 'ws' | 'wss';
  path?: string;
  reconnectMinMs?: number;
  reconnectMaxMs?: number;
  WebSocketImpl?: WebSocketConstructor;
  locationProtocol?: string;
}

const WS_CONNECTING = 0;
const WS_OPEN = 1;
const DEFAULT_RECONNECT_MIN_MS = 500;
const DEFAULT_RECONNECT_MAX_MS = 5000;
const MAX_QUEUED_COMMANDS = 32;

function getDefaultLocationProtocol(): string | undefined {
  if (typeof globalThis === 'undefined') return undefined;
  const loc = (globalThis as { location?: { protocol?: string } }).location;
  return typeof loc?.protocol === 'string' ? loc.protocol : undefined;
}

function getDefaultWebSocketImpl(): WebSocketConstructor | undefined {
  if (typeof globalThis === 'undefined') return undefined;
  const ctor = (globalThis as { WebSocket?: WebSocketConstructor }).WebSocket;
  return typeof ctor === 'function' ? ctor : undefined;
}

export function buildWebSocketUrl(
  host: string,
  options?: {
    protocol?: 'ws' | 'wss';
    path?: string;
    locationProtocol?: string;
  }
): string {
  const raw = host.trim();
  const path = options?.path ?? '/ws';
  const normalizedPath = path.startsWith('/') ? path : `/${path}`;

  if (raw.startsWith('ws://') || raw.startsWith('wss://')) {
    const schemeEnd = raw.indexOf('://') + 3;
    const slashIdx = raw.indexOf('/', schemeEnd);
    if (slashIdx === -1 || slashIdx === raw.length - 1) {
      const clean = raw.replace(/\/+$/, '');
      return `${clean}${normalizedPath}`;
    }
    return raw;
  }

  let scheme: 'ws' | 'wss' = options?.protocol ?? 'ws';
  let cleanHost = raw;

  if (raw.startsWith('https://')) {
    scheme = options?.protocol ?? 'wss';
    cleanHost = raw.slice('https://'.length);
  } else if (raw.startsWith('http://')) {
    scheme = options?.protocol ?? 'ws';
    cleanHost = raw.slice('http://'.length);
  } else if (!options?.protocol) {
    const locProto = options?.locationProtocol ?? getDefaultLocationProtocol();
    if (locProto === 'https:') {
      scheme = 'wss';
    }
  }

  cleanHost = cleanHost.replace(/\/+$/, '');
  const slashIdx = cleanHost.indexOf('/');
  if (slashIdx !== -1) {
    return `${scheme}://${cleanHost}`;
  }
  return `${scheme}://${cleanHost}${normalizedPath}`;
}

export class WebSocketTransport implements CoreTransport {
  private readonly url: string;
  private readonly reconnectMinMs: number;
  private readonly reconnectMaxMs: number;
  private readonly WebSocketImpl?: WebSocketConstructor;

  private ws: WebSocketLike | null = null;
  private connectionState: TransportConnectionState = 'disconnected';
  private manuallyDisconnected = true;
  private reconnectAttempt = 0;
  private reconnectTimer: ReturnType<typeof setTimeout> | null = null;
  private visibilityAttached = false;
  private readonly commandQueue: ClientCommand[] = [];

  private readonly eventListeners = new Set<(event: CoreEvent) => void>();
  private readonly previewListeners = new Set<(frame: PreviewFrame) => void>();
  private readonly connectionListeners = new Set<
    (state: TransportConnectionState) => void
  >();

  private readonly handleVisibilityChange = (): void => {
    if (typeof document === 'undefined') return;
    if (
      document.visibilityState === 'visible' &&
      !this.manuallyDisconnected &&
      this.connectionState !== 'connected'
    ) {
      const ready = this.ws?.readyState;
      if (ready !== WS_OPEN && ready !== WS_CONNECTING) {
        this.clearReconnectTimer();
        this.reconnectAttempt = 0;
        this.openSocket('reconnecting');
      }
    }
  };

  constructor(options: WebSocketTransportOptions) {
    this.url = buildWebSocketUrl(options.host, {
      protocol: options.protocol,
      path: options.path,
      locationProtocol: options.locationProtocol,
    });
    this.reconnectMinMs = Math.max(
      50,
      options.reconnectMinMs ?? DEFAULT_RECONNECT_MIN_MS
    );
    this.reconnectMaxMs = Math.max(
      this.reconnectMinMs,
      options.reconnectMaxMs ?? DEFAULT_RECONNECT_MAX_MS
    );
    this.WebSocketImpl = options.WebSocketImpl;
  }

  getUrl(): string {
    return this.url;
  }

  getConnectionState(): TransportConnectionState {
    return this.connectionState;
  }

  connect(): void {
    this.manuallyDisconnected = false;
    this.attachVisibilityListener();

    if (
      this.ws &&
      (this.ws.readyState === WS_OPEN || this.ws.readyState === WS_CONNECTING)
    ) {
      return;
    }

    this.clearReconnectTimer();
    this.reconnectAttempt = 0;
    this.openSocket('connecting');
  }

  disconnect(): void {
    this.manuallyDisconnected = true;
    this.clearReconnectTimer();
    this.detachVisibilityListener();
    this.commandQueue.length = 0;

    if (this.ws) {
      const socket = this.ws;
      this.ws = null;
      socket.onopen = null;
      socket.onclose = null;
      socket.onerror = null;
      socket.onmessage = null;
      try {
        socket.close(1000, 'Client disconnect');
      } catch {
        // Ignore close failures during teardown
      }
    }

    this.setConnectionState('disconnected');
  }

  sendCommand(cmd: ClientCommand): void {
    if (this.manuallyDisconnected) {
      return;
    }
    if (this.ws && this.ws.readyState === WS_OPEN) {
      this.ws.send(JSON.stringify(cmd));
      return;
    }
    if (this.commandQueue.length >= MAX_QUEUED_COMMANDS) {
      this.commandQueue.shift();
    }
    this.commandQueue.push(cmd);
  }

  sendTouchDelta(frame: TouchDeltaFrame): void {
    if (this.manuallyDisconnected || !this.ws || this.ws.readyState !== WS_OPEN) {
      return;
    }
    const bytes = encodeTouchDelta(frame);
    this.ws.send(bytes);
  }

  onEvent(cb: (event: CoreEvent) => void): () => void {
    this.eventListeners.add(cb);
    return () => {
      this.eventListeners.delete(cb);
    };
  }

  onPreviewFrame(cb: (frame: PreviewFrame) => void): () => void {
    this.previewListeners.add(cb);
    return () => {
      this.previewListeners.delete(cb);
    };
  }

  onConnectionState(
    cb: (state: TransportConnectionState) => void
  ): () => void {
    this.connectionListeners.add(cb);
    return () => {
      this.connectionListeners.delete(cb);
    };
  }

  private openSocket(initialState: TransportConnectionState): void {
    const Ctor = this.WebSocketImpl ?? getDefaultWebSocketImpl();
    if (!Ctor) {
      this.setConnectionState('disconnected');
      throw new Error('WebSocket implementation is unavailable in this runtime');
    }

    this.setConnectionState(initialState);
    const socket = new Ctor(this.url);
    socket.binaryType = 'arraybuffer';
    this.ws = socket;

    socket.onopen = () => {
      if (this.ws !== socket || this.manuallyDisconnected) {
        return;
      }
      this.reconnectAttempt = 0;
      this.setConnectionState('connected');
      this.flushCommandQueue();
    };

    socket.onmessage = (msg: { data: unknown }) => {
      if (this.ws !== socket || this.manuallyDisconnected) {
        return;
      }
      this.handleIncomingMessage(msg.data);
    };

    socket.onerror = () => {
      // Close event handles reconnect backoff cleanly
    };

    socket.onclose = () => {
      if (this.ws !== socket) {
        return;
      }
      this.ws = null;
      if (this.manuallyDisconnected) {
        this.setConnectionState('disconnected');
        return;
      }
      this.scheduleReconnect();
    };
  }

  private handleIncomingMessage(data: unknown): void {
    if (typeof data === 'string') {
      try {
        const parsed = JSON.parse(data) as CoreEvent;
        if (parsed && typeof parsed.type === 'string') {
          for (const listener of this.eventListeners) {
            listener(parsed);
          }
        }
      } catch {
        // Ignore malformed JSON frames
      }
      return;
    }

    if (data instanceof ArrayBuffer) {
      this.handleBinaryPayload(new Uint8Array(data));
      return;
    }

    if (ArrayBuffer.isView(data)) {
      this.handleBinaryPayload(
        new Uint8Array(data.buffer, data.byteOffset, data.byteLength)
      );
      return;
    }

    if (
      typeof Blob !== 'undefined' &&
      data instanceof Blob &&
      typeof data.arrayBuffer === 'function'
    ) {
      void data.arrayBuffer().then((buf) => {
        if (!this.manuallyDisconnected) {
          this.handleBinaryPayload(new Uint8Array(buf));
        }
      });
    }
  }

  private handleBinaryPayload(bytes: Uint8Array): void {
    if (bytes.byteLength === 0) {
      return;
    }
    if (bytes[0] === OPCODE_UI_PREVIEW_JPEG) {
      try {
        const frame = decodePreviewFrame(bytes);
        for (const listener of this.previewListeners) {
          listener(frame);
        }
      } catch {
        // Ignore malformed binary preview frames
      }
    }
  }

  private flushCommandQueue(): void {
    if (!this.ws || this.ws.readyState !== WS_OPEN) {
      return;
    }
    while (this.commandQueue.length > 0 && this.ws.readyState === WS_OPEN) {
      const cmd = this.commandQueue.shift()!;
      this.ws.send(JSON.stringify(cmd));
    }
  }

  private scheduleReconnect(): void {
    this.clearReconnectTimer();
    this.setConnectionState('reconnecting');

    const delayMs = Math.min(
      this.reconnectMaxMs,
      this.reconnectMinMs * Math.pow(2, this.reconnectAttempt)
    );
    this.reconnectAttempt += 1;

    this.reconnectTimer = setTimeout(() => {
      this.reconnectTimer = null;
      if (!this.manuallyDisconnected) {
        this.openSocket('reconnecting');
      }
    }, delayMs);
  }

  private clearReconnectTimer(): void {
    if (this.reconnectTimer !== null) {
      clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }
  }

  private attachVisibilityListener(): void {
    if (
      this.visibilityAttached ||
      typeof document === 'undefined' ||
      typeof document.addEventListener !== 'function'
    ) {
      return;
    }
    document.addEventListener('visibilitychange', this.handleVisibilityChange);
    this.visibilityAttached = true;
  }

  private detachVisibilityListener(): void {
    if (
      !this.visibilityAttached ||
      typeof document === 'undefined' ||
      typeof document.removeEventListener !== 'function'
    ) {
      return;
    }
    document.removeEventListener(
      'visibilitychange',
      this.handleVisibilityChange
    );
    this.visibilityAttached = false;
  }

  private setConnectionState(state: TransportConnectionState): void {
    if (this.connectionState === state) return;
    this.connectionState = state;
    for (const listener of this.connectionListeners) {
      listener(state);
    }
  }
}
