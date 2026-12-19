import { describe, expect, it } from 'vitest';
import {
  computeInterpolatedPositionMs,
  computeLiveEdgeMs,
  createOptimisticTimelineStore,
  formatClockTime,
  formatDurationMs,
  resolveTimelineState,
} from '../src/timeline.js';
import type { EpgProgram, PlayerSnapshot } from '../src/types.js';

function makeSnapshot(overrides: Partial<PlayerSnapshot> = {}): PlayerSnapshot {
  return {
    serverTimeMs: 1_000_000,
    lastAckTxId: 0,
    mode: 'live',
    channelId: 'ch_1',
    contentId: null,
    paused: false,
    speed: 1,
    positionMs: 1_000_000,
    bufferedAheadMs: 4000,
    window: {
      minSeekMs: 900_000,
      maxSeekMs: 1_000_000,
      seekable: true,
    },
    ...overrides,
  };
}

describe('timeline math & optimistic store', () => {
  it('interpolates live, archive, vod, paused, and idle positions', () => {
    const live = makeSnapshot();
    expect(computeLiveEdgeMs(live, 1_000_000, 1_002_500)).toBe(1_002_500);
    expect(computeInterpolatedPositionMs(live, 1_000_000, 1_002_500)).toBe(1_002_500);

    const paused = makeSnapshot({ paused: true, positionMs: 950_000 });
    expect(computeInterpolatedPositionMs(paused, 1_000_000, 1_005_000)).toBe(950_000);

    const archiveFast = makeSnapshot({
      mode: 'archive',
      positionMs: 940_000,
      speed: 2,
    });
    expect(computeInterpolatedPositionMs(archiveFast, 1_000_000, 1_005_000)).toBe(950_000);

    const vod = makeSnapshot({
      mode: 'vod',
      channelId: null,
      contentId: 'movie_1',
      positionMs: 58_000,
      speed: 2,
      window: { minSeekMs: 0, maxSeekMs: 60_000, seekable: true },
    });
    expect(computeInterpolatedPositionMs(vod, 1_000_000, 1_005_000)).toBe(60_000);

    const idle = makeSnapshot({ mode: 'idle', channelId: null, positionMs: 1234 });
    expect(computeInterpolatedPositionMs(idle, 1_000_000, 1_005_000)).toBe(0);
    expect(computeLiveEdgeMs(idle, 1_000_000, 1_005_000)).toBe(0);
  });

  it('transitions archive -> live and resets speed -> 1 within 1500ms of liveEdgeMs', () => {
    const programs: EpgProgram[] = [
      {
        id: 'p1',
        channelId: 'ch_1',
        title: 'Prev Show',
        startMs: 900_000,
        endMs: 960_000,
      },
      {
        id: 'p2',
        channelId: 'ch_1',
        title: 'Now Show',
        startMs: 960_000,
        endMs: 1_060_000,
      },
      {
        id: 'p3',
        channelId: 'ch_1',
        title: 'Next Show',
        startMs: 1_060_000,
        endMs: 1_120_000,
      },
    ];

    const archiveLagging = makeSnapshot({
      mode: 'archive',
      positionMs: 990_000,
      speed: 2,
    });
    const resolvedLagging = resolveTimelineState(
      archiveLagging,
      1_000_000,
      1_002_000,
      programs
    );
    expect(resolvedLagging.effectiveMode).toBe('archive');
    expect(resolvedLagging.effectiveSpeed).toBe(2);
    expect(resolvedLagging.positionMs).toBe(994_000);
    expect(resolvedLagging.liveEdgeMs).toBe(1_002_000);
    expect(resolvedLagging.lagFromLiveMs).toBe(8_000);
    expect(resolvedLagging.previousProgram?.id).toBe('p1');
    expect(resolvedLagging.currentProgram?.id).toBe('p2');
    expect(resolvedLagging.nextProgram?.id).toBe('p3');
    expect(resolvedLagging.progressFraction).toBeCloseTo(0.34, 4);

    // At nowMs = 1_009_000: liveEdge = 1_009_000, position = 990_000 + 18_000 = 1_008_000 -> lag = 1_000 <= 1500ms
    const resolvedNearLive = resolveTimelineState(
      archiveLagging,
      1_000_000,
      1_009_000,
      programs
    );
    expect(resolvedNearLive.effectiveMode).toBe('live');
    expect(resolvedNearLive.effectiveSpeed).toBe(1);
    expect(resolvedNearLive.lagFromLiveMs).toBe(1_000);
  });

  it('formats durations and clock times accurately', () => {
    expect(formatDurationMs(0)).toBe('0:00');
    expect(formatDurationMs(65_000)).toBe('1:05');
    expect(formatDurationMs(-(3600 + 19 * 60 + 27) * 1000)).toBe('-1:19:27');
    expect(formatClockTime(Date.UTC(2026, 0, 1, 9, 5, 3), { timeZone: 'UTC' })).toBe('09:05');
    expect(
      formatClockTime(Date.UTC(2026, 0, 1, 9, 5, 3), {
        timeZone: 'UTC',
        includeSeconds: true,
      })
    ).toBe('09:05:03');
  });

  it('applies optimistic txId commands, prunes on ack, and rolls back on COMMAND_ERROR', () => {
    const initial = makeSnapshot({
      positionMs: 1_000_000,
      window: { minSeekMs: 900_000, maxSeekMs: 1_000_000, seekable: true },
    });
    const store = createOptimisticTimelineStore(initial, 1_000_000);

    const tx1 = store.allocateTxId();
    store.enqueue({ type: 'SEEK_TO', txId: tx1, targetMs: 930_000 }, 1_000_100);

    const afterSeek = store.getEffectiveSnapshot();
    expect(afterSeek.hasPendingTx).toBe(true);
    expect(afterSeek.snapshot.mode).toBe('archive');
    expect(afterSeek.snapshot.positionMs).toBe(930_000);

    const tx2 = store.allocateTxId();
    store.enqueue({ type: 'SET_SPEED', txId: tx2, speed: 2 }, 1_000_200);
    expect(store.getEffectiveSnapshot().snapshot.speed).toBe(2);
    expect(store.getEffectiveSnapshot().snapshot.abrCap).toBe('720p');

    // Simulate error on tx2: tx1 remains intact, tx2 is rolled back
    store.onCommandError({
      txId: tx2,
      code: 'STREAM_UNAVAILABLE',
      message: 'Failed speed change',
    });
    expect(store.getState().pendingTxQueue).toHaveLength(1);
    expect(store.getEffectiveSnapshot().snapshot.speed).toBe(1);
    expect(store.getEffectiveSnapshot().snapshot.mode).toBe('archive');
    expect(store.getState().lastError?.txId).toBe(tx2);

    // Core acknowledges tx1
    store.onPlayerState(
      makeSnapshot({
        serverTimeMs: 1_000_500,
        lastAckTxId: tx1,
        mode: 'archive',
        positionMs: 930_400,
        window: { minSeekMs: 900_000, maxSeekMs: 1_000_500, seekable: true },
      }),
      1_000_500
    );
    expect(store.getState().pendingTxQueue).toHaveLength(0);
    expect(store.getEffectiveSnapshot().hasPendingTx).toBe(false);
    expect(store.getEffectiveSnapshot().snapshot.positionMs).toBe(930_400);
  });

  it('reverts completely to confirmed state when sole pending tx errors', () => {
    const initial = makeSnapshot({ mode: 'live', paused: false, positionMs: 1_000_000 });
    const store = createOptimisticTimelineStore(initial, 1_000_000);
    const tx1 = store.allocateTxId();
    store.enqueue({ type: 'SET_PAUSED', txId: tx1, paused: true }, 1_000_100);
    expect(store.getEffectiveSnapshot().snapshot.paused).toBe(true);

    store.onCommandError({
      txId: tx1,
      code: 'OUT_OF_WINDOW',
      message: 'Cannot pause',
    });
    expect(store.getEffectiveSnapshot().hasPendingTx).toBe(false);
    expect(store.getEffectiveSnapshot().snapshot.paused).toBe(false);
  });

  it('transitions archive -> live and resets speed -> 1 across 1.25x, 1.5x, and 2x speeds', () => {
    for (const speed of [1.25, 1.5, 2] as const) {
      const archive = makeSnapshot({
        mode: 'archive',
        positionMs: 990_000,
        speed,
      });
      // Advance enough time so speed*(elapsed) catches up the 10_000ms lag + 1_000_000 liveEdge advance
      const elapsed = Math.ceil(10_000 / (speed - 1));
      const resolved = resolveTimelineState(archive, 1_000_000, 1_000_000 + elapsed, []);
      expect(resolved.effectiveMode).toBe('live');
      expect(resolved.effectiveSpeed).toBe(1);
    }
  });

  it('preserves tx1 confirmed state when tx1 succeeds (lastAckTxId: 1) before tx2 fails (txId: 2)', () => {
    const initial = makeSnapshot({
      positionMs: 1_000_000,
      window: { minSeekMs: 900_000, maxSeekMs: 1_000_000, seekable: true },
    });
    const store = createOptimisticTimelineStore(initial, 1_000_000);

    const tx1 = store.allocateTxId();
    store.enqueue({ type: 'SEEK_TO', txId: tx1, targetMs: 940_000 }, 1_000_050);

    const tx2 = store.allocateTxId();
    store.enqueue({ type: 'SET_SPEED', txId: tx2, speed: 2 }, 1_000_100);

    // tx1 succeeds first via PLAYER_STATE with lastAckTxId: 1
    store.onPlayerState(
      makeSnapshot({
        serverTimeMs: 1_000_200,
        lastAckTxId: tx1,
        mode: 'archive',
        positionMs: 940_150,
        speed: 1,
      }),
      1_000_200
    );
    expect(store.getState().pendingTxQueue.map((t) => t.txId)).toEqual([tx2]);
    expect(store.getEffectiveSnapshot().snapshot.speed).toBe(2);

    // tx2 fails with COMMAND_ERROR -> rolls back to confirmed tx1 archive state
    store.onCommandError({
      txId: tx2,
      code: 'STREAM_UNAVAILABLE',
      message: 'Speed rejected',
    });
    expect(store.getEffectiveSnapshot().hasPendingTx).toBe(false);
    expect(store.getEffectiveSnapshot().snapshot.mode).toBe('archive');
    expect(store.getEffectiveSnapshot().snapshot.positionMs).toBe(940_150);
    expect(store.getEffectiveSnapshot().snapshot.speed).toBe(1);
  });

  it('ignores stale out-of-order PLAYER_STATE packets with older lastAckTxId or serverTimeMs', () => {
    const initial = makeSnapshot({
      serverTimeMs: 1_000_000,
      lastAckTxId: 0,
      mode: 'live',
      positionMs: 1_000_000,
    });
    const store = createOptimisticTimelineStore(initial, 1_000_000);

    // Newer packet arrives first (lastAckTxId: 2, serverTimeMs: 1_005_000)
    store.onPlayerState(
      makeSnapshot({
        serverTimeMs: 1_005_000,
        lastAckTxId: 2,
        mode: 'archive',
        positionMs: 950_000,
        speed: 2,
      }),
      1_005_000
    );

    // Delayed out-of-order packet arrives later (lastAckTxId: 1, serverTimeMs: 1_001_000)
    store.onPlayerState(
      makeSnapshot({
        serverTimeMs: 1_001_000,
        lastAckTxId: 1,
        mode: 'archive',
        positionMs: 940_000,
        speed: 1,
      }),
      1_006_000
    );

    expect(store.getState().confirmedSnapshot.lastAckTxId).toBe(2);
    expect(store.getState().confirmedSnapshot.serverTimeMs).toBe(1_005_000);
    expect(store.getState().confirmedSnapshot.speed).toBe(2);

    // Delayed tick with equal lastAckTxId: 2 but older serverTimeMs: 1_003_000 must also be ignored
    store.onPlayerState(
      makeSnapshot({
        serverTimeMs: 1_003_000,
        lastAckTxId: 2,
        mode: 'archive',
        positionMs: 945_000,
        speed: 2,
      }),
      1_007_000
    );

    expect(store.getState().confirmedSnapshot.serverTimeMs).toBe(1_005_000);
    expect(store.getState().confirmedSnapshot.positionMs).toBe(950_000);
  });

  it('allows explicit session reset via onWelcome or force option', () => {
    const initial = makeSnapshot({
      serverTimeMs: 1_005_000,
      lastAckTxId: 7,
      mode: 'archive',
      positionMs: 950_000,
    });
    const store = createOptimisticTimelineStore(initial, 1_005_000);
    const tx = store.allocateTxId();
    store.enqueue({ type: 'SET_PAUSED', txId: tx, paused: true }, 1_005_100);

    store.onWelcome(
      makeSnapshot({
        serverTimeMs: 200_000,
        lastAckTxId: 0,
        mode: 'live',
        positionMs: 200_000,
      }),
      200_000
    );

    expect(store.getState().confirmedSnapshot.lastAckTxId).toBe(0);
    expect(store.getState().confirmedSnapshot.serverTimeMs).toBe(200_000);
    expect(store.getState().pendingTxQueue).toEqual([]);
    expect(store.allocateTxId()).toBe(1);

    // Direct onPlayerState with { force: true } also overrides out-of-order guard
    store.onPlayerState(
      makeSnapshot({
        serverTimeMs: 250_000,
        lastAckTxId: 4,
        mode: 'archive',
        positionMs: 240_000,
      }),
      250_000
    );
    store.onPlayerState(
      makeSnapshot({
        serverTimeMs: 100_000,
        lastAckTxId: 0,
        mode: 'live',
        positionMs: 100_000,
      }),
      100_000,
      { force: true }
    );
    expect(store.getState().confirmedSnapshot.lastAckTxId).toBe(0);
    expect(store.getState().confirmedSnapshot.serverTimeMs).toBe(100_000);
  });
});
