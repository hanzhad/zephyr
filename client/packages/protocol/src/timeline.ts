import type {
  ClientCommand,
  CommandErrorCode,
  EpgProgram,
  PlaybackMode,
  PlayerSnapshot,
} from './types.js';

export const LIVE_EDGE_SNAP_THRESHOLD_MS = 1500;

export interface ResolvedTimelineState {
  positionMs: number;
  liveEdgeMs: number;
  effectiveMode: PlaybackMode;
  effectiveSpeed: number;
  currentProgram: EpgProgram | null;
  previousProgram: EpgProgram | null;
  nextProgram: EpgProgram | null;
  progressFraction: number;
  lagFromLiveMs: number;
}

export interface OptimisticTx {
  txId: number;
  command: ClientCommand;
  preSnapshot: PlayerSnapshot;
  createdAtMs: number;
}

export interface OptimisticTimelineError {
  txId: number;
  code: CommandErrorCode;
  message: string;
}

export interface OptimisticTimelineState {
  confirmedSnapshot: PlayerSnapshot;
  confirmedAtMs: number;
  pendingTxQueue: OptimisticTx[];
  lastError: OptimisticTimelineError | null;
}

export interface EffectivePlayerResult {
  snapshot: PlayerSnapshot;
  receivedAtMs: number;
  hasPendingTx: boolean;
}

function clamp(value: number, min: number, max: number): number {
  if (max <= min) return min;
  if (value < min) return min;
  if (value > max) return max;
  return value;
}

function clamp01(value: number): number {
  if (!Number.isFinite(value)) return 0;
  if (value <= 0) return 0;
  if (value >= 1) return 1;
  return value;
}

function pad2(n: number): string {
  return n < 10 ? `0${n}` : `${n}`;
}

export function computeLiveEdgeMs(
  snapshot: PlayerSnapshot,
  receivedAtMs: number,
  nowMs: number
): number {
  if (snapshot.mode === 'idle') {
    return 0;
  }
  if (snapshot.mode === 'vod') {
    return Math.max(0, snapshot.window.maxSeekMs);
  }
  const elapsed = snapshot.paused ? 0 : Math.max(0, nowMs - receivedAtMs);
  return snapshot.window.maxSeekMs + elapsed;
}

export function computeInterpolatedPositionMs(
  snapshot: PlayerSnapshot,
  receivedAtMs: number,
  nowMs: number
): number {
  if (snapshot.mode === 'idle') {
    return 0;
  }
  const elapsed = Math.max(0, nowMs - receivedAtMs);
  const raw = snapshot.paused
    ? snapshot.positionMs
    : snapshot.positionMs + elapsed * snapshot.speed;

  if (snapshot.mode === 'vod') {
    return clamp(raw, 0, Math.max(0, snapshot.window.maxSeekMs));
  }

  const liveEdgeMs = computeLiveEdgeMs(snapshot, receivedAtMs, nowMs);
  const minSeekMs = Math.min(snapshot.window.minSeekMs, liveEdgeMs);
  return clamp(raw, minSeekMs, liveEdgeMs);
}

export function findProgramsAtPosition(
  programs: readonly EpgProgram[],
  channelId: string | null,
  positionMs: number
): {
  currentProgram: EpgProgram | null;
  previousProgram: EpgProgram | null;
  nextProgram: EpgProgram | null;
} {
  if (!channelId || programs.length === 0) {
    return { currentProgram: null, previousProgram: null, nextProgram: null };
  }

  const sorted = programs
    .filter((p) => p.channelId === channelId)
    .sort((a, b) => a.startMs - b.startMs || a.endMs - b.endMs);

  if (sorted.length === 0) {
    return { currentProgram: null, previousProgram: null, nextProgram: null };
  }

  const currentIdx = sorted.findIndex(
    (p) => p.startMs <= positionMs && positionMs < p.endMs
  );

  if (currentIdx !== -1) {
    return {
      currentProgram: sorted[currentIdx],
      previousProgram: currentIdx > 0 ? sorted[currentIdx - 1] : null,
      nextProgram: currentIdx + 1 < sorted.length ? sorted[currentIdx + 1] : null,
    };
  }

  let previousProgram: EpgProgram | null = null;
  let nextProgram: EpgProgram | null = null;

  for (const program of sorted) {
    if (program.endMs <= positionMs) {
      previousProgram = program;
    } else if (program.startMs > positionMs && nextProgram === null) {
      nextProgram = program;
    }
  }

  return { currentProgram: null, previousProgram, nextProgram };
}

export function resolveTimelineState(
  snapshot: PlayerSnapshot,
  receivedAtMs: number,
  nowMs: number,
  programs: readonly EpgProgram[] = []
): ResolvedTimelineState {
  const liveEdgeMs = computeLiveEdgeMs(snapshot, receivedAtMs, nowMs);
  const positionMs = computeInterpolatedPositionMs(
    snapshot,
    receivedAtMs,
    nowMs
  );

  let effectiveMode: PlaybackMode = snapshot.mode;
  let effectiveSpeed = snapshot.speed;

  if (
    snapshot.mode === 'archive' &&
    !snapshot.paused &&
    snapshot.speed >= 1 &&
    liveEdgeMs - positionMs <= LIVE_EDGE_SNAP_THRESHOLD_MS
  ) {
    effectiveMode = 'live';
    effectiveSpeed = 1;
  }

  const lagFromLiveMs =
    effectiveMode === 'live' || effectiveMode === 'archive'
      ? Math.max(0, liveEdgeMs - positionMs)
      : 0;

  const { currentProgram, previousProgram, nextProgram } =
    findProgramsAtPosition(programs, snapshot.channelId, positionMs);

  let progressFraction = 0;
  if (effectiveMode === 'vod') {
    progressFraction =
      snapshot.window.maxSeekMs > 0
        ? clamp01(positionMs / snapshot.window.maxSeekMs)
        : 0;
  } else if (effectiveMode === 'live' || effectiveMode === 'archive') {
    if (currentProgram && currentProgram.endMs > currentProgram.startMs) {
      progressFraction = clamp01(
        (positionMs - currentProgram.startMs) /
          (currentProgram.endMs - currentProgram.startMs)
      );
    } else if (liveEdgeMs > snapshot.window.minSeekMs) {
      progressFraction = clamp01(
        (positionMs - snapshot.window.minSeekMs) /
          (liveEdgeMs - snapshot.window.minSeekMs)
      );
    } else {
      progressFraction = 1;
    }
  }

  return {
    positionMs,
    liveEdgeMs,
    effectiveMode,
    effectiveSpeed,
    currentProgram,
    previousProgram,
    nextProgram,
    progressFraction,
    lagFromLiveMs,
  };
}

export function formatDurationMs(ms: number): string {
  if (!Number.isFinite(ms)) return '0:00';
  const sign = ms < 0 ? '-' : '';
  const totalSeconds = Math.floor(Math.abs(ms) / 1000);
  const hours = Math.floor(totalSeconds / 3600);
  const minutes = Math.floor((totalSeconds % 3600) / 60);
  const seconds = totalSeconds % 60;

  if (hours > 0) {
    return `${sign}${hours}:${pad2(minutes)}:${pad2(seconds)}`;
  }
  return `${sign}${minutes}:${pad2(seconds)}`;
}

export function formatClockTime(
  unixMs: number,
  options?: { timeZone?: string; includeSeconds?: boolean }
): string {
  if (!Number.isFinite(unixMs)) return '--:--';
  const date = new Date(unixMs);
  const includeSeconds = options?.includeSeconds ?? false;

  if (options?.timeZone === 'UTC') {
    const h = pad2(date.getUTCHours());
    const m = pad2(date.getUTCMinutes());
    return includeSeconds ? `${h}:${m}:${pad2(date.getUTCSeconds())}` : `${h}:${m}`;
  }

  if (options?.timeZone && typeof Intl !== 'undefined' && Intl.DateTimeFormat) {
    try {
      const parts = new Intl.DateTimeFormat('en-GB', {
        hour: '2-digit',
        minute: '2-digit',
        ...(includeSeconds ? { second: '2-digit' } : {}),
        hour12: false,
        timeZone: options.timeZone,
      }).formatToParts(date);
      const map = Object.fromEntries(parts.map((p) => [p.type, p.value]));
      if (map.hour && map.minute) {
        return includeSeconds && map.second
          ? `${map.hour}:${map.minute}:${map.second}`
          : `${map.hour}:${map.minute}`;
      }
    } catch {
      // Fall back to local Date getters when timeZone is unsupported
    }
  }

  const h = pad2(date.getHours());
  const m = pad2(date.getMinutes());
  return includeSeconds ? `${h}:${m}:${pad2(date.getSeconds())}` : `${h}:${m}`;
}

function hasTxId(
  cmd: ClientCommand
): cmd is Extract<ClientCommand, { txId: number }> {
  return 'txId' in cmd && typeof cmd.txId === 'number';
}

export function applyOptimisticCommandToSnapshot(
  snapshot: PlayerSnapshot,
  command: ClientCommand,
  baseReceivedAtMs: number,
  commandTimeMs: number
): PlayerSnapshot {
  const currentPos = computeInterpolatedPositionMs(
    snapshot,
    baseReceivedAtMs,
    commandTimeMs
  );
  const liveEdge = computeLiveEdgeMs(snapshot, baseReceivedAtMs, commandTimeMs);

  switch (command.type) {
    case 'SEEK_TO': {
      if (snapshot.mode === 'idle') return snapshot;
      if (snapshot.mode === 'vod') {
        const clamped = clamp(command.targetMs, 0, Math.max(0, snapshot.window.maxSeekMs));
        return {
          ...snapshot,
          serverTimeMs: commandTimeMs,
          positionMs: clamped,
        };
      }
      const minSeek = Math.min(snapshot.window.minSeekMs, liveEdge);
      const clamped = clamp(command.targetMs, minSeek, liveEdge);
      const isAtLiveEdge = liveEdge - clamped <= LIVE_EDGE_SNAP_THRESHOLD_MS;
      return {
        ...snapshot,
        serverTimeMs: commandTimeMs,
        mode: isAtLiveEdge ? 'live' : 'archive',
        speed: isAtLiveEdge ? 1 : snapshot.speed,
        positionMs: clamped,
        window: {
          ...snapshot.window,
          maxSeekMs: liveEdge,
        },
      };
    }

    case 'SET_PAUSED':
      return {
        ...snapshot,
        serverTimeMs: commandTimeMs,
        paused: command.paused,
        positionMs: currentPos,
        window:
          snapshot.mode === 'live' || snapshot.mode === 'archive'
            ? { ...snapshot.window, maxSeekMs: liveEdge }
            : snapshot.window,
      };

    case 'SET_SPEED':
      return {
        ...snapshot,
        serverTimeMs: commandTimeMs,
        speed: command.speed,
        positionMs: currentPos,
        abrCap: command.speed > 1.25 ? '720p' : snapshot.abrCap,
        window:
          snapshot.mode === 'live' || snapshot.mode === 'archive'
            ? { ...snapshot.window, maxSeekMs: liveEdge }
            : snapshot.window,
      };

    case 'PLAY_CHANNEL': {
      const isArchive = command.startTimestampMs !== undefined;
      const targetPos = command.startTimestampMs ?? commandTimeMs;
      return {
        ...snapshot,
        serverTimeMs: commandTimeMs,
        mode: isArchive ? 'archive' : 'live',
        channelId: command.channelId,
        contentId: null,
        episodeId: null,
        sourceApp: 'sweettv',
        paused: false,
        speed: 1,
        positionMs: targetPos,
      };
    }

    case 'PLAY_CONTENT':
      return {
        ...snapshot,
        serverTimeMs: commandTimeMs,
        mode: 'vod',
        channelId: null,
        contentId: command.contentId,
        episodeId: command.episodeId ?? null,
        sourceApp: command.source === 'youtube' ? 'youtube' : 'sweettv',
        paused: false,
        speed: 1,
        positionMs: Math.max(0, command.startOffsetMs ?? 0),
      };

    case 'STOP_PLAYBACK':
      return {
        ...snapshot,
        serverTimeMs: commandTimeMs,
        mode: 'idle',
        channelId: null,
        contentId: null,
        programId: null,
        episodeId: null,
        paused: false,
        speed: 1,
        positionMs: 0,
        bufferedAheadMs: 0,
      };

    case 'SET_VOLUME': {
      const currentVol = snapshot.volume ?? 100;
      const nextVol =
        command.volume !== undefined
          ? clamp(Math.round(command.volume), 0, 100)
          : command.delta !== undefined
            ? clamp(Math.round(currentVol + command.delta), 0, 100)
            : currentVol;
      return {
        ...snapshot,
        volume: nextVol,
        muted: command.muted !== undefined ? command.muted : snapshot.muted,
      };
    }

    default:
      return snapshot;
  }
}

export function createOptimisticTimelineState(
  initialSnapshot: PlayerSnapshot,
  receivedAtMs = initialSnapshot.serverTimeMs
): OptimisticTimelineState {
  return {
    confirmedSnapshot: initialSnapshot,
    confirmedAtMs: receivedAtMs,
    pendingTxQueue: [],
    lastError: null,
  };
}

export function getEffectivePlayerSnapshot(
  state: OptimisticTimelineState
): EffectivePlayerResult {
  if (state.pendingTxQueue.length === 0) {
    return {
      snapshot: state.confirmedSnapshot,
      receivedAtMs: state.confirmedAtMs,
      hasPendingTx: false,
    };
  }

  let snapshot = state.confirmedSnapshot;
  let receivedAtMs = state.confirmedAtMs;

  for (const tx of state.pendingTxQueue) {
    snapshot = applyOptimisticCommandToSnapshot(
      snapshot,
      tx.command,
      receivedAtMs,
      tx.createdAtMs
    );
    receivedAtMs = tx.createdAtMs;
  }

  return {
    snapshot,
    receivedAtMs,
    hasPendingTx: true,
  };
}

export function enqueueOptimisticCommand(
  state: OptimisticTimelineState,
  command: ClientCommand,
  createdAtMs = Date.now()
): OptimisticTimelineState {
  if (!hasTxId(command)) {
    return state;
  }

  const pre = getEffectivePlayerSnapshot(state);
  const tx: OptimisticTx = {
    txId: command.txId,
    command,
    preSnapshot: pre.snapshot,
    createdAtMs,
  };

  return {
    ...state,
    pendingTxQueue: [...state.pendingTxQueue, tx],
    lastError: null,
  };
}

export interface ApplyPlayerSnapshotOptions {
  /** Force update (for example, on WELCOME / session reset) even if counters reset. */
  force?: boolean;
}

export function applyPlayerSnapshot(
  state: OptimisticTimelineState,
  snapshot: PlayerSnapshot,
  receivedAtMs = snapshot.serverTimeMs,
  options?: ApplyPlayerSnapshotOptions
): OptimisticTimelineState {
  if (
    !options?.force &&
    (snapshot.lastAckTxId < state.confirmedSnapshot.lastAckTxId ||
      snapshot.serverTimeMs < state.confirmedSnapshot.serverTimeMs)
  ) {
    return state;
  }

  const remaining = state.pendingTxQueue.filter(
    (tx) => tx.txId > snapshot.lastAckTxId
  );

  return {
    ...state,
    confirmedSnapshot: snapshot,
    confirmedAtMs: receivedAtMs,
    pendingTxQueue: remaining,
  };
}

export function applyWelcomeSnapshot(
  _state: OptimisticTimelineState,
  snapshot: PlayerSnapshot,
  receivedAtMs = snapshot.serverTimeMs
): OptimisticTimelineState {
  return createOptimisticTimelineState(snapshot, receivedAtMs);
}

export function applyCommandError(
  state: OptimisticTimelineState,
  error: OptimisticTimelineError
): OptimisticTimelineState {
  const hadMatch = state.pendingTxQueue.some((tx) => tx.txId === error.txId);
  const remaining = hadMatch
    ? state.pendingTxQueue.filter((tx) => tx.txId !== error.txId)
    : state.pendingTxQueue;

  return {
    ...state,
    pendingTxQueue: remaining,
    lastError: error,
  };
}

export interface OptimisticTimelineStore {
  allocateTxId(): number;
  getState(): OptimisticTimelineState;
  getEffectiveSnapshot(): EffectivePlayerResult;
  enqueue(command: ClientCommand, nowMs?: number): OptimisticTimelineState;
  onPlayerState(
    snapshot: PlayerSnapshot,
    receivedAtMs?: number,
    options?: ApplyPlayerSnapshotOptions
  ): OptimisticTimelineState;
  onWelcome(snapshot: PlayerSnapshot, receivedAtMs?: number): OptimisticTimelineState;
  onCommandError(error: OptimisticTimelineError): OptimisticTimelineState;
}

export function createOptimisticTimelineStore(
  initialSnapshot: PlayerSnapshot,
  receivedAtMs = initialSnapshot.serverTimeMs
): OptimisticTimelineStore {
  let state = createOptimisticTimelineState(initialSnapshot, receivedAtMs);
  let nextTxId = Math.max(1, initialSnapshot.lastAckTxId + 1);

  return {
    allocateTxId(): number {
      const id = nextTxId;
      nextTxId += 1;
      return id;
    },
    getState(): OptimisticTimelineState {
      return state;
    },
    getEffectiveSnapshot(): EffectivePlayerResult {
      return getEffectivePlayerSnapshot(state);
    },
    enqueue(command: ClientCommand, nowMs = Date.now()): OptimisticTimelineState {
      if (hasTxId(command) && command.txId >= nextTxId) {
        nextTxId = command.txId + 1;
      }
      state = enqueueOptimisticCommand(state, command, nowMs);
      return state;
    },
    onPlayerState(
      snapshot: PlayerSnapshot,
      recvMs = snapshot.serverTimeMs,
      options?: ApplyPlayerSnapshotOptions
    ): OptimisticTimelineState {
      const nextState = applyPlayerSnapshot(state, snapshot, recvMs, options);
      if (nextState !== state && snapshot.lastAckTxId >= nextTxId) {
        nextTxId = snapshot.lastAckTxId + 1;
      }
      state = nextState;
      return state;
    },
    onWelcome(
      snapshot: PlayerSnapshot,
      recvMs = snapshot.serverTimeMs
    ): OptimisticTimelineState {
      state = applyWelcomeSnapshot(state, snapshot, recvMs);
      nextTxId = Math.max(1, snapshot.lastAckTxId + 1);
      return state;
    },
    onCommandError(error: OptimisticTimelineError): OptimisticTimelineState {
      state = applyCommandError(state, error);
      return state;
    },
  };
}
