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

/** Minimal bidirectional transport required by createKernelClient. */
export interface KernelTransport {
  send(command: ClientCommand): Promise<void>;
  subscribe(listener: (event: CoreEvent) => void): Unsubscribe;
}

/** Kernel client port extended with transport cleanup. */
export interface KernelClient extends KernelClientPort {
  dispose(): void;
}

type EventListener = (event: CoreEvent) => void;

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
