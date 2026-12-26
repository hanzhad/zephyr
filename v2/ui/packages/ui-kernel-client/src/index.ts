/**
 * Transport-agnostic kernel client implementing KernelClientPort.
 * Maintains local playback and audio snapshots from incoming CoreEvent messages
 * and fans events out to registered subscribers.
 */

import type {
  AudioSnapshot,
  ClientCommand,
  CoreEvent,
  PlaybackSnapshot,
} from "contracts-ts";
import type { KernelClientPort, Unsubscribe } from "ui-ports";

/** Maximum permitted UTF-8 byte size for a single protocol v1 WS frame. */
export const MAX_FRAME_BYTES = 64 * 1024;

const PROTOCOL_VERSION = 1;
const utf8Encoder = new TextEncoder();

/** Minimal bidirectional transport required by createKernelClient. */
export interface KernelTransport {
  send(command: ClientCommand): Promise<void>;
  subscribe(listener: (event: CoreEvent) => void): Unsubscribe;
}

/** Kernel client port extended with transport cleanup. */
export interface KernelClient extends KernelClientPort {
  dispose(): void;
}

/** Minimal WebSocket-compatible interface for dependency injection. */
export interface WsSocketLike {
  readonly readyState: number;
  onopen: (() => void) | null;
  onclose: (() => void) | null;
  onmessage: ((event: { data: unknown }) => void) | null;
  onerror: ((event: unknown) => void) | null;
  send(data: string): void;
  close(): void;
}

/** Configuration for createWsKernelTransport. */
export interface WsKernelTransportOptions {
  url: string;
  createSocket: (url: string) => WsSocketLike;
  schedule?: (fn: () => void, delayMs: number) => unknown;
  cancelSchedule?: (handle: unknown) => void;
  initialBackoffMs?: number;
  maxBackoffMs?: number;
}

/** Kernel transport backed by WebSocket protocol v1 framing. */
export interface WsKernelTransport extends KernelTransport {
  dispose(): void;
}

type EventListener = (event: CoreEvent) => void;

function utf8ByteLength(text: string): number {
  return utf8Encoder.encode(text).byteLength;
}

/** Encode a ClientCommand inside a protocol v1 envelope, enforcing MAX_FRAME_BYTES. */
export function encodeCommandFrame(command: ClientCommand): string {
  const frame = JSON.stringify({
    protocol: { version: PROTOCOL_VERSION },
    payload: command,
  });
  const bytes = utf8ByteLength(frame);
  if (bytes > MAX_FRAME_BYTES) {
    throw new Error(`Frame exceeds MAX_FRAME_BYTES (${bytes} > ${MAX_FRAME_BYTES})`);
  }
  return frame;
}

/** Decode and validate a protocol v1 CoreEvent envelope, rejecting v2 and >64 KiB frames. */
export function decodeEventFrame(raw: string): CoreEvent {
  if (typeof raw !== "string") {
    throw new Error("Event frame must be a UTF-8 JSON string");
  }
  const bytes = utf8ByteLength(raw);
  if (bytes > MAX_FRAME_BYTES) {
    throw new Error(`Frame exceeds MAX_FRAME_BYTES (${bytes} > ${MAX_FRAME_BYTES})`);
  }
  const parsed: unknown = JSON.parse(raw);
  if (typeof parsed !== "object" || parsed === null) {
    throw new Error("Event frame must be a JSON object");
  }
  const env = parsed as Record<string, unknown>;
  const protocol = env.protocol;
  if (
    typeof protocol !== "object" ||
    protocol === null ||
    (protocol as Record<string, unknown>).version !== PROTOCOL_VERSION
  ) {
    throw new Error("Unsupported protocol version; expected version 1");
  }
  const payload = env.payload;
  if (payload === null || (typeof payload !== "object" && typeof payload !== "string")) {
    throw new Error("Event frame payload is missing or invalid");
  }
  return payload as CoreEvent;
}

function extractStateRev(event: CoreEvent): number | null {
  if (typeof event !== "object" || event === null) {
    return null;
  }
  if ("PlaybackState" in event && typeof event.PlaybackState.state_rev === "number") {
    return event.PlaybackState.state_rev;
  }
  if ("AudioState" in event && typeof event.AudioState.state_rev === "number") {
    return event.AudioState.state_rev;
  }
  return null;
}

/**
 * Create a reconnecting WebSocket transport speaking protocol v1 JSON envelopes.
 * Automatically sends Resync { since_rev } on reconnect with bounded exponential backoff.
 */
export function createWsKernelTransport(
  options: WsKernelTransportOptions,
): WsKernelTransport {
  const createSocket = options.createSocket;
  if (typeof createSocket !== "function") {
    throw new Error("createWsKernelTransport requires a createSocket factory");
  }
  const schedule = options.schedule ?? ((fn: () => void, ms: number) => setTimeout(fn, ms));
  const cancelSchedule =
    options.cancelSchedule ??
    ((handle: unknown) => clearTimeout(handle as ReturnType<typeof setTimeout>));
  const initialBackoffMs = options.initialBackoffMs ?? 100;
  const maxBackoffMs = options.maxBackoffMs ?? 5000;

  let socket: WsSocketLike | null = null;
  let lastSeenRev = 0;
  let hasConnectedOnce = false;
  let backoffAttempt = 0;
  let reconnectHandle: unknown = null;
  let disposed = false;
  let nextListenerId = 1;
  const listeners = new Map<number, EventListener>();

  function connect(): void {
    if (disposed) {
      return;
    }
    const ws = createSocket(options.url);
    socket = ws;

    ws.onopen = () => {
      if (disposed || socket !== ws) {
        return;
      }
      backoffAttempt = 0;
      if (hasConnectedOnce) {
        ws.send(encodeCommandFrame({ Resync: { since_rev: lastSeenRev } }));
      }
      hasConnectedOnce = true;
    };

    ws.onmessage = (event) => {
      if (disposed || socket !== ws || typeof event.data !== "string") {
        return;
      }
      let decoded: CoreEvent;
      try {
        decoded = decodeEventFrame(event.data);
      } catch {
        return;
      }
      const rev = extractStateRev(decoded);
      if (rev !== null && rev > lastSeenRev) {
        lastSeenRev = rev;
      }
      for (const listener of [...listeners.values()]) {
        listener(decoded);
      }
    };

    ws.onclose = () => {
      if (disposed || socket !== ws) {
        return;
      }
      const delayMs = Math.min(maxBackoffMs, initialBackoffMs * Math.pow(2, backoffAttempt));
      backoffAttempt += 1;
      reconnectHandle = schedule(() => {
        reconnectHandle = null;
        if (!disposed) {
          connect();
        }
      }, delayMs);
    };
  }

  connect();

  return {
    send(command: ClientCommand): Promise<void> {
      try {
        const frame = encodeCommandFrame(command);
        if (disposed || socket === null || socket.readyState !== 1) {
          return Promise.reject(new Error("WS transport is not connected"));
        }
        socket.send(frame);
        return Promise.resolve();
      } catch (err) {
        return Promise.reject(err);
      }
    },

    subscribe(listener: EventListener): Unsubscribe {
      if (disposed) {
        return () => {};
      }
      const id = nextListenerId++;
      listeners.set(id, listener);
      let active = true;
      return () => {
        if (!active) {
          return;
        }
        active = false;
        listeners.delete(id);
      };
    },

    dispose(): void {
      if (disposed) {
        return;
      }
      disposed = true;
      if (reconnectHandle !== null) {
        cancelSchedule(reconnectHandle);
        reconnectHandle = null;
      }
      listeners.clear();
      if (socket !== null) {
        const ws = socket;
        socket = null;
        ws.close();
      }
    },
  };
}

const DEFAULT_PLAYBACK_SNAPSHOT: PlaybackSnapshot = {
  phase: "Idle",
  gen: 0,
  media_id: null,
  position_sec: 0,
};

const DEFAULT_AUDIO_SNAPSHOT: AudioSnapshot = {
  volume_pct: 100,
  muted: false,
  active_route: {
    kind: "Null",
    device_id: "",
    label: "None",
  },
  is_fallback: false,
};

function clonePlaybackSnapshot(snapshot: PlaybackSnapshot): PlaybackSnapshot {
  return {
    phase: snapshot.phase,
    gen: snapshot.gen,
    media_id: snapshot.media_id,
    position_sec: snapshot.position_sec,
  };
}

function cloneAudioSnapshot(snapshot: AudioSnapshot): AudioSnapshot {
  return {
    volume_pct: snapshot.volume_pct,
    muted: snapshot.muted,
    active_route: {
      kind: snapshot.active_route.kind,
      device_id: snapshot.active_route.device_id,
      label: snapshot.active_route.label,
    },
    is_fallback: snapshot.is_fallback,
  };
}

/**
 * Create a kernel client bound to an injected transport.
 * Subscribes immediately so playback and audio snapshots stay current
 * even before UI listeners attach.
 */
export function createKernelClient(transport: KernelTransport): KernelClient {
  let playbackSnapshot = clonePlaybackSnapshot(DEFAULT_PLAYBACK_SNAPSHOT);
  let audioSnapshot = cloneAudioSnapshot(DEFAULT_AUDIO_SNAPSHOT);
  let lastPlaybackRev: number | null = null;
  let lastAudioRev: number | null = null;
  let disposed = false;
  let nextListenerId = 1;
  const listeners = new Map<number, EventListener>();

  const unsubscribeTransport = transport.subscribe((event: CoreEvent) => {
    if (disposed) {
      return;
    }

    if (typeof event === "object" && event !== null) {
      if ("PlaybackState" in event) {
        const { state_rev, snapshot } = event.PlaybackState;
        if (lastPlaybackRev !== null && state_rev < lastPlaybackRev) {
          return;
        }
        lastPlaybackRev = state_rev;
        playbackSnapshot = clonePlaybackSnapshot(snapshot);
      } else if ("AudioState" in event) {
        const { state_rev, snapshot } = event.AudioState;
        if (lastAudioRev !== null && state_rev < lastAudioRev) {
          return;
        }
        lastAudioRev = state_rev;
        audioSnapshot = cloneAudioSnapshot(snapshot);
      }
    }

    for (const listener of [...listeners.values()]) {
      listener(event);
    }
  });

  return {
    send(command: ClientCommand): Promise<void> {
      return transport.send(command);
    },

    subscribe(listener: EventListener): Unsubscribe {
      if (disposed) {
        return () => {};
      }
      const id = nextListenerId++;
      listeners.set(id, listener);
      let active = true;
      return () => {
        if (!active) {
          return;
        }
        active = false;
        listeners.delete(id);
      };
    },

    getPlaybackSnapshot(): PlaybackSnapshot {
      return clonePlaybackSnapshot(playbackSnapshot);
    },

    getAudioSnapshot(): AudioSnapshot {
      return cloneAudioSnapshot(audioSnapshot);
    },

    dispose(): void {
      if (disposed) {
        return;
      }
      disposed = true;
      listeners.clear();
      unsubscribeTransport();
    },
  };
}
