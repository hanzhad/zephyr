/**
 * Canonical TypeScript port interfaces for the TV UI shell.
 * Implementations live in adapter packages; this package contains only pure contracts.
 */

import type {
  AudioSnapshot,
  ClientCommand,
  CoreEvent,
  KeyCode,
  PlaybackSnapshot,
} from "contracts-ts";

/** Disposes an active event subscription. */
export type Unsubscribe = () => void;

/** Port for communicating with the headless kernel runtime. */
export interface KernelClientPort {
  send(command: ClientCommand): Promise<void>;
  subscribe(listener: (event: CoreEvent) => void): Unsubscribe;
  getPlaybackSnapshot(): PlaybackSnapshot;
  getAudioSnapshot(): AudioSnapshot;
}

/** Monotonic / wall-clock time source for deterministic UI timing. */
export interface ClockPort {
  nowMs(): number;
}

/** Platform-agnostic 10-foot focus navigation backend. */
export interface FocusBackendPort {
  getFocusedId(): string | null;
  setFocusedId(id: string | null): void;
  handleKey(key: KeyCode): string | null;
}
