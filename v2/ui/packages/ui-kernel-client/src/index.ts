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
export function createKernelClient(transport: KernelTransport): KernelClientPort {
  let playbackSnapshot = clonePlaybackSnapshot(DEFAULT_PLAYBACK_SNAPSHOT);
  let audioSnapshot = cloneAudioSnapshot(DEFAULT_AUDIO_SNAPSHOT);
  const listeners = new Set<(event: CoreEvent) => void>();

  transport.subscribe((event: CoreEvent) => {
    if (typeof event === "object" && event !== null) {
      if ("PlaybackState" in event) {
        playbackSnapshot = clonePlaybackSnapshot(event.PlaybackState.snapshot);
      } else if ("AudioState" in event) {
        audioSnapshot = cloneAudioSnapshot(event.AudioState.snapshot);
      }
    }

    for (const listener of [...listeners]) {
      listener(event);
    }
  });

  return {
    send(command: ClientCommand): Promise<void> {
      return transport.send(command);
    },

    subscribe(listener: (event: CoreEvent) => void): Unsubscribe {
      listeners.add(listener);
      let active = true;
      return () => {
        if (!active) {
          return;
        }
        active = false;
        listeners.delete(listener);
      };
    },

    getPlaybackSnapshot(): PlaybackSnapshot {
      return clonePlaybackSnapshot(playbackSnapshot);
    },

    getAudioSnapshot(): AudioSnapshot {
      return cloneAudioSnapshot(audioSnapshot);
    },
  };
}
