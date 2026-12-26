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