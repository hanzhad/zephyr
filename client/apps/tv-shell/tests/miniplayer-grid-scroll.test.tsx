import { describe, expect, it } from 'vitest';
import { mountTvApp } from '@tvos/reconciler';
import { CanvasBackend } from '@tvos/reconciler/canvas';
import type {
  PlayerSnapshot,
  SceneOp,
  SystemStateSnapshot,
  TvOsHostBridge,
  TvOsHostEvent,
  VodCatalogItem,
} from '@tvos/protocol';
import { TvShellApp } from '../src/index.js';

function flushReact(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, 20));
}

function makeSystem(): SystemStateSnapshot {
  return {
    lang: 'en',
    audioOut: 'hdmi',
    cecState: 'on',
    qualityCap: '1080p',
    favourites: [],
    resumePositions: {},
    ytKeysConfigured: true,
    ytSignedIn: true,
    sweettvSignedIn: true,
    deviceIp: '192.168.2.2',
    networkKind: 'wifi',
  };
}

function makePlayer(
  mode: PlayerSnapshot['mode'],
  channelId: string | null = null
): PlayerSnapshot {
  const now = Date.now();
  return {
    serverTimeMs: now,
    lastAckTxId: 0,
    mode,
    channelId,
    contentId: null,
    paused: false,
    speed: 1,
    positionMs: now,
    bufferedAheadMs: 10_000,
    window: {
      minSeekMs: now - 3_600_000,
      maxSeekMs: now,
      seekable: mode !== 'idle',
    },
  };
}

function countFocusedCards(backend: CanvasBackend, cardWidth: number): number {
  const snap = backend.getSceneSnapshot();
  let count = 0;
  for (const node of Object.values(snap.nodes)) {
    if (
      node.type === 'view' &&
      node.layout.width === cardWidth &&
      node.style.borderWidth === 3
    ) {
      count += 1;
    }
  }
  return count;
}

describe('MiniPlayer toggle grid scroll & focus visibility regression', () => {
  it('keeps the focused cinema poster visible when MiniPlayer turns ON from column 3', async () => {
    const backend = new CanvasBackend({ imageLoader: () => {} });
    let listener: ((event: TvOsHostEvent) => void) | null = null;
    const bridge: TvOsHostBridge = {
      flushOps(batch: SceneOp[]) {
        backend.applyOps(batch);
      },
      sendCommand() {},
      onEvent(cb) {
        listener = cb;
        return () => {
          listener = null;
        };
      },
    };
    const emit = (event: TvOsHostEvent) => listener?.(event);

    const mounted = mountTvApp(<TvShellApp bridge={bridge} initialLocale="en" />, bridge);
    emit({ type: 'SYSTEM_STATE', system: makeSystem() });
    emit({
      type: 'WELCOME',
      protocolVersion: 1,
      channels: [
        {
          id: 'ch1',
          number: 1,
          title: 'Channel 1',
          logoUri: '',
          archiveHours: 72,
          categories: ['main'],
        },
      ],
      player: makePlayer('idle'),
    });
    await flushReact();

    // Home -> SWEET.TV -> Shows (VodCinemaTemplate)
    emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    emit({ type: 'KEY_INPUT', key: 'MENU', repeat: false });
    emit({ type: 'KEY_INPUT', key: 'UP', repeat: false });
    emit({ type: 'KEY_INPUT', key: 'UP', repeat: false });
    emit({ type: 'KEY_INPUT', key: 'UP', repeat: false });
    emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();

    const items: VodCatalogItem[] = Array.from({ length: 6 }, (_, i) => ({
      id: `show_${i}`,
      kind: 'show_vod',
      title: `Show ${i}`,
      posterUri: `cache://poster/show_${i}`,
    }));
    emit({
      type: 'CATALOG_SLICE',
      source: 'sweettv',
      section: 'shows',
      total: 6,
      offset: 0,
      items,
    });
    await flushReact();

    // Move to index 3 (4th card in 5-col collapsed-rail row, borderless poster FocusFrame width = 308 + 6 = 314)
    emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    await flushReact();
    expect(countFocusedCards(backend, 314)).toBe(1);

    // External playback starts MiniPlayer -> cols shrink from 5 to 3 (visibleRows=1, borderless poster FocusFrame width = 316 + 6 = 322).
    // gridScrollRow must advance so focused index 3 remains visible on screen.
    emit({ type: 'PLAYER_STATE', player: makePlayer('live', 'ch1') });
    await flushReact();
    expect(countFocusedCards(backend, 322)).toBe(1);

    mounted.unmount();
    backend.destroy();
  });
});
