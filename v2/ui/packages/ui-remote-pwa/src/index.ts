/**
 * Companion remote PWA controller built strictly on top of KernelClientPort.
 * Maps D-pad/navigation keys, playback controls, audio controls, and search state
 * without depending on raw transport globals or legacy prefixes.
 */

import type {
  AudioSnapshot,
  KeyCode,
  PlaybackGen,
  PlaybackSnapshot,
  ProviderError,
  ToastKind,
} from "contracts-ts";
import type { KernelClientPort, Unsubscribe } from "ui-ports";

/** Toast notification surfaced from CoreEvent::Toast. */
export interface ToastNotification {
  kind: ToastKind;
  message: string;
}

/** Reactive state snapshot exposed by RemoteController. */
export interface RemoteState {
  playback: PlaybackSnapshot;
  audio: AudioSnapshot;
  lastToast: ToastNotification | null;
  searchQuery: string;
}

/** Listener notified whenever RemoteState changes. */
export type RemoteStateListener = (state: RemoteState) => void;

/** Minimal catalog search response item. */
export interface CatalogSearchItem {
  id: string;
  title: string;
  [key: string]: unknown;
}

/** Minimal fetch signature used by searchCatalog. */
export type FetchLike = (url: string) => Promise<{
  ok: boolean;
  status: number;
  json(): Promise<unknown>;
}>;

/** Companion remote controller interface. */
export interface RemoteController {
  pressKey(key: KeyCode): Promise<void>;
  play(mediaId: string, gen: PlaybackGen): Promise<void>;
  pause(): Promise<void>;
  resume(): Promise<void>;
  seek(positionSec: number): Promise<void>;
  stop(): Promise<void>;
  setVolume(levelPct: number): Promise<void>;
  setMute(muted: boolean): Promise<void>;
  toggleMute(): Promise<void>;
  setSearchQuery(query: string): void;
  getState(): RemoteState;
  subscribe(listener: RemoteStateListener): Unsubscribe;
  dispose(): void;
}

function escapeHtml(value: string): string {
  return value
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;")
    .replaceAll("'", "&#39;");
}

/** Map a typed ProviderError to a user-facing ToastNotification. */
export function formatProviderErrorToast(error: ProviderError): ToastNotification {
  if ("DrmUnsupported" in error) {
    return {
      kind: "Error",
      message: `DRM unsupported: ${error.DrmUnsupported.scheme}`,
    };
  }
  if ("AuthRequired" in error) {
    return {
      kind: "Error",
      message: `Authentication required: ${error.AuthRequired.provider}`,
    };
  }
  if ("VaultLocked" in error) {
    return {
      kind: "Warning",
      message: `Vault locked: ${error.VaultLocked.provider}`,
    };
  }
  if ("RateLimited" in error) {
    const retry = error.RateLimited.retry_after_sec;
    return {
      kind: "Warning",
      message: retry !== null ? `Rate limited; retry in ${retry}s` : "Rate limited; retry shortly",
    };
  }
  if ("Network" in error) {
    return {
      kind: "Error",
      message: `Network error: ${error.Network.message}`,
    };
  }
  return {
    kind: "Warning",
    message: `Not found: ${error.NotFound.resource}`,
  };
}

/** Query the local catalog search endpoint with a URL-encoded query string. */
export async function searchCatalog(
  query: string,
  fetchImpl?: FetchLike,
): Promise<CatalogSearchItem[]> {
  const fn = fetchImpl ?? (globalThis.fetch as unknown as FetchLike);
  const url = `/api/v1/catalog/search?q=${encodeURIComponent(query)}`;
  const res = await fn(url);
  if (!res.ok) {
    throw new Error(`Catalog search failed with HTTP ${res.status}`);
  }
  const data = await res.json();
  return Array.isArray(data) ? (data as CatalogSearchItem[]) : [];
}

/** Render the dark-glass companion Phone Remote PWA HTML speaking protocol v1 WS envelopes. */
export function renderRemoteHtml(state?: Partial<RemoteState>): string {
  const toast = state?.lastToast ?? null;
  const volume = state?.audio?.volume_pct ?? 100;
  const muted = state?.audio?.muted ?? false;
  const query = escapeHtml(state?.searchQuery ?? "");
  const phase = escapeHtml(state?.playback?.phase ?? "Idle");
  const toastHtml = toast
    ? `<div id="toast" class="toast toast-${escapeHtml(toast.kind.toLowerCase())}" role="status">${escapeHtml(toast.kind)}: ${escapeHtml(toast.message)}</div>`
    : `<div id="toast" class="toast hidden" role="status"></div>`;

  return `<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover" />
<title>Phone Remote</title>
<style>
  :root { color-scheme: dark; }
  * { box-sizing: border-box; }
  body {
    margin: 0;
    min-height: 100vh;
    font-family: system-ui, -apple-system, sans-serif;
    background: radial-gradient(circle at top, #1f2937, #0b0f17 65%);
    color: #f3f4f6;
    display: flex;
    justify-content: center;
    padding: 16px;
  }
  .shell { width: 100%; max-width: 420px; display: grid; gap: 14px; }
  .glass {
    background: rgba(255, 255, 255, 0.08);
    border: 1px solid rgba(255, 255, 255, 0.14);
    border-radius: 18px;
    padding: 14px;
    backdrop-filter: blur(18px);
    -webkit-backdrop-filter: blur(18px);
  }
  .toast { padding: 10px 12px; border-radius: 12px; font-size: 13px; }
  .toast.hidden { display: none; }
  .toast-error { background: rgba(220, 38, 38, 0.25); border: 1px solid rgba(248, 113, 113, 0.5); }
  .toast-warning { background: rgba(217, 119, 6, 0.25); border: 1px solid rgba(251, 191, 36, 0.5); }
  .row { display: flex; gap: 10px; align-items: center; justify-content: space-between; }
  .dpad { display: grid; grid-template-columns: repeat(3, 1fr); gap: 8px; }
  button {
    border: 1px solid rgba(255, 255, 255, 0.16);
    background: rgba(255, 255, 255, 0.1);
    color: inherit;
    border-radius: 12px;
    padding: 12px;
    font-weight: 600;
    cursor: pointer;
  }
  input[type="search"] {
    flex: 1;
    border: 1px solid rgba(255, 255, 255, 0.18);
    background: rgba(0, 0, 0, 0.28);
    color: inherit;
    border-radius: 12px;
    padding: 10px 12px;
  }
  input[type="range"] { flex: 1; }
  h2 { margin: 0 0 8px; font-size: 14px; opacity: 0.85; }
  ul { margin: 8px 0 0; padding-left: 18px; font-size: 13px; }
</style>
</head>
<body>
  <main class="shell">
    ${toastHtml}
    <section class="glass row" aria-label="Playback status">
      <span>State: <strong id="phase">${phase}</strong></span>
      <button type="button" data-key="PlayPause">Play / Pause</button>
    </section>
    <section class="glass" aria-label="Search">
      <form id="search-form" class="row">
        <input id="search-input" type="search" value="${query}" placeholder="Search catalog..." />
        <button type="submit">Search</button>
      </form>
      <ul id="search-results"></ul>
    </section>
    <section class="glass dpad" aria-label="D-Pad">
      <span></span>
      <button type="button" data-key="Up">Up</button>
      <span></span>
      <button type="button" data-key="Left">Left</button>
      <button type="button" data-key="Select">OK</button>
      <button type="button" data-key="Right">Right</button>
      <span></span>
      <button type="button" data-key="Down">Down</button>
      <span></span>
    </section>
    <section class="glass row" aria-label="Navigation">
      <button type="button" data-key="Back">Back</button>
      <button type="button" data-key="Home">Home</button>
    </section>
    <section class="glass row" aria-label="Volume and Mute">
      <button type="button" data-key="VolumeDown">Vol -</button>
      <input id="volume-slider" type="range" min="0" max="100" value="${volume}" aria-label="Volume" />
      <button type="button" data-key="VolumeUp">Vol +</button>
      <button type="button" data-key="Mute" aria-pressed="${muted ? "true" : "false"}">Mute</button>
    </section>
    <section class="glass" aria-label="Browse and EPG">
      <h2>Browse / EPG</h2>
      <div id="epg-list">Live channels and guide ready.</div>
    </section>
  </main>
  <script>
    const wsProto = location.protocol === "https:" ? "wss:" : "ws:";
    const SocketCtor = Reflect.get(globalThis, "WebSocket");
    const ws = typeof SocketCtor === "function"
      ? new SocketCtor(wsProto + "//" + location.host + "/ws")
      : null;
    function sendCmd(payload) {
      if (ws && ws.readyState === 1) {
        ws.send(JSON.stringify({ protocol: { version: 1 }, payload }));
      }
    }
    document.querySelectorAll("[data-key]").forEach((btn) => {
      btn.addEventListener("click", () => {
        sendCmd({ HardwareKey: btn.getAttribute("data-key") });
      });
    });
    document.getElementById("volume-slider").addEventListener("input", (ev) => {
      const level_pct = Number(ev.target.value);
      sendCmd({ AudioControl: { SetVolume: { level_pct } } });
    });
    document.getElementById("search-form").addEventListener("submit", async (ev) => {
      ev.preventDefault();
      const q = document.getElementById("search-input").value;
      const res = await fetch("/api/v1/catalog/search?q=" + encodeURIComponent(q));
      const items = res.ok ? await res.json() : [];
      const list = document.getElementById("search-results");
      list.textContent = "";
      for (const item of items) {
        const li = document.createElement("li");
        li.textContent = item.title || item.id;
        list.appendChild(li);
      }
    });
  </script>
</body>
</html>`;
}

function clampVolumePct(levelPct: number): number {
  if (!Number.isFinite(levelPct)) {
    return levelPct === Infinity ? 100 : 0;
  }
  return Math.max(0, Math.min(100, levelPct));
}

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

function cloneToast(toast: ToastNotification | null): ToastNotification | null {
  if (toast === null) {
    return null;
  }
  return {
    kind: toast.kind,
    message: toast.message,
  };
}

/**
 * Create a companion remote controller bound to a KernelClientPort instance.
 * Subscribes immediately so playback, audio, and toast state stay synchronized.
 */
export function createRemoteController(
  client: KernelClientPort,
): RemoteController {
  let playback = clonePlaybackSnapshot(client.getPlaybackSnapshot());
  let audio = cloneAudioSnapshot(client.getAudioSnapshot());
  let lastToast: ToastNotification | null = null;
  let searchQuery = "";
  let disposed = false;
  let nextListenerId = 1;
  const listeners = new Map<number, RemoteStateListener>();

  function getState(): RemoteState {
    return {
      playback: clonePlaybackSnapshot(playback),
      audio: cloneAudioSnapshot(audio),
      lastToast: cloneToast(lastToast),
      searchQuery,
    };
  }

  function notify(): void {
    if (disposed) {
      return;
    }
    const snapshot = getState();
    for (const listener of [...listeners.values()]) {
      listener(snapshot);
    }
  }

  const unsubscribeClient = client.subscribe((event) => {
    if (disposed || typeof event !== "object" || event === null) {
      return;
    }

    if ("PlaybackState" in event) {
      playback = clonePlaybackSnapshot(event.PlaybackState.snapshot);
      notify();
    } else if ("AudioState" in event) {
      audio = cloneAudioSnapshot(event.AudioState.snapshot);
      notify();
    } else if ("Toast" in event) {
      lastToast = {
        kind: event.Toast.kind,
        message: event.Toast.message,
      };
      notify();
    }
  });

  function currentGen(): PlaybackGen {
    return client.getPlaybackSnapshot().gen;
  }

  return {
    pressKey(key: KeyCode): Promise<void> {
      return client.send({ HardwareKey: key });
    },

    play(mediaId: string, gen: PlaybackGen): Promise<void> {
      return client.send({ Play: { media_id: mediaId, gen } });
    },

    pause(): Promise<void> {
      return client.send({ Pause: { expected_gen: currentGen() } });
    },

    resume(): Promise<void> {
      return client.send({ Resume: { expected_gen: currentGen() } });
    },

    seek(positionSec: number): Promise<void> {
      return client.send({
        Seek: { expected_gen: currentGen(), position_sec: positionSec },
      });
    },

    stop(): Promise<void> {
      return client.send({ Stop: { expected_gen: currentGen() } });
    },

    setVolume(levelPct: number): Promise<void> {
      return client.send({
        AudioControl: { SetVolume: { level_pct: clampVolumePct(levelPct) } },
      });
    },

    setMute(muted: boolean): Promise<void> {
      return client.send({ AudioControl: { SetMute: { muted } } });
    },

    toggleMute(): Promise<void> {
      const nextMuted = !client.getAudioSnapshot().muted;
      return client.send({ AudioControl: { SetMute: { muted: nextMuted } } });
    },

    setSearchQuery(query: string): void {
      if (disposed) {
        return;
      }
      searchQuery = query;
      notify();
    },

    getState,

    subscribe(listener: RemoteStateListener): Unsubscribe {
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
      listeners.clear();
      unsubscribeClient();
    },
  };
}
