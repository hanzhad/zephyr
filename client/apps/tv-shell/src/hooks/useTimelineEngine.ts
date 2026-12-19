import { useCallback, useEffect, useRef, useState } from 'react';
import {
  createOptimisticTimelineStore,
  resolveTimelineState,
  type ClientCommand,
  type EpgProgram,
  type OptimisticTimelineError,
  type PlayerSnapshot,
  type ResolvedTimelineState,
  type TvOsHostBridge,
} from '@tvos/protocol';

const IDLE_SNAPSHOT: PlayerSnapshot = {
  serverTimeMs: 0,
  lastAckTxId: 0,
  mode: 'idle',
  channelId: null,
  contentId: null,
  paused: false,
  speed: 1,
  positionMs: 0,
  bufferedAheadMs: 0,
  window: {
    minSeekMs: 0,
    maxSeekMs: 0,
    seekable: false,
  },
  sourceApp: null,
  programId: null,
  episodeId: null,
  title: null,
  posterUri: null,
  volume: 65,
  muted: false,
  abrCap: '1080p',
  drmProtected: false,
};

export interface TimelineEngineApi {
  effectiveSnapshot: PlayerSnapshot;
  resolved: ResolvedTimelineState;
  hasPendingTx: boolean;
  lastError: OptimisticTimelineError | null;
  clearError: () => void;
  allocateTxId: () => number;
  sendOptimisticCommand: (buildCmd: (txId: number) => ClientCommand) => number;
  onWelcomeSnapshot: (snapshot: PlayerSnapshot) => void;
  onPlayerSnapshot: (snapshot: PlayerSnapshot) => void;
  onCommandError: (error: OptimisticTimelineError) => void;
}

const DEFAULT_NOW_FN = () => Date.now();

export function useTimelineEngine(
  bridge: TvOsHostBridge,
  programs: readonly EpgProgram[],
  enable60FpsLoop: boolean,
  nowFn: () => number = DEFAULT_NOW_FN
): TimelineEngineApi {
  const storeRef = useRef(
    createOptimisticTimelineStore(IDLE_SNAPSHOT, nowFn())
  );
  const [, setVersion] = useState(0);
  const [lastError, setLastError] = useState<OptimisticTimelineError | null>(null);

  const bump = useCallback(() => {
    setVersion((v) => v + 1);
  }, []);

  const onWelcomeSnapshot = useCallback(
    (snapshot: PlayerSnapshot) => {
      storeRef.current.onWelcome(snapshot, nowFn());
      bump();
    },
    [bump, nowFn]
  );

  const onPlayerSnapshot = useCallback(
    (snapshot: PlayerSnapshot) => {
      storeRef.current.onPlayerState(snapshot, nowFn());
      bump();
    },
    [bump, nowFn]
  );

  const onCommandError = useCallback(
    (error: OptimisticTimelineError) => {
      storeRef.current.onCommandError(error);
      setLastError(error);
      bump();
    },
    [bump]
  );

  const clearError = useCallback(() => {
    setLastError(null);
  }, []);

  const allocateTxId = useCallback((): number => {
    return storeRef.current.allocateTxId();
  }, []);

  const sendOptimisticCommand = useCallback(
    (buildCmd: (txId: number) => ClientCommand): number => {
      const txId = storeRef.current.allocateTxId();
      const cmd = buildCmd(txId);
      storeRef.current.enqueue(cmd, nowFn());
      bump();
      bridge.sendCommand(cmd);
      return txId;
    },
    [bridge, bump, nowFn]
  );

  const effective = storeRef.current.getEffectiveSnapshot();
  const isPlaying = effective.snapshot.mode !== 'idle' && !effective.snapshot.paused;

  useEffect(() => {
    if (!enable60FpsLoop || !isPlaying) {
      return undefined;
    }
    const timer = setInterval(() => {
      setVersion((v) => v + 1);
    }, 16);
    return () => {
      clearInterval(timer);
    };
  }, [enable60FpsLoop, isPlaying]);

  const nowMs = nowFn();
  const resolved = resolveTimelineState(
    effective.snapshot,
    effective.receivedAtMs,
    nowMs,
    programs
  );

  return {
    effectiveSnapshot: effective.snapshot,
    resolved,
    hasPendingTx: effective.hasPendingTx,
    lastError,
    clearError,
    allocateTxId,
    sendOptimisticCommand,
    onWelcomeSnapshot,
    onPlayerSnapshot,
    onCommandError,
  };
}
