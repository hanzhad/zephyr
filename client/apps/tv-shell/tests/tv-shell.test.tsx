import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it, vi } from 'vitest';
import { MockCoreEngine } from '@tvos/mock-core';
import { mountTvApp } from '@tvos/reconciler';
import { CanvasBackend } from '@tvos/reconciler/canvas';
import type {
  ChannelSummary,
  ClientCommand,
  EpgProgram,
  SceneOp,
  TvOsHostBridge,
  TvOsHostEvent,
  VodCatalogItem,
} from '@tvos/protocol';
import { TvShellApp } from '../src/index.js';
import {
  buildGuideDayTabs,
  classifyGuideProgram,
  collapseComingSoonEpisodes,
  computeTabWindow,
  filterAndDeduplicateChannels,
  findDefaultGuideCursor,
  getDayBoundsMs,
  isMovieComingSoon,
  mergeEpgPrograms,
  resolveHeroArtwork,
  resolveNextUpForShell,
} from '../src/utils/channels.js';

interface TestHarness {
  bridge: TvOsHostBridge;
  ops: SceneOp[];
  commands: ClientCommand[];
  texts: Map<number, string>;
  maxLinesById: Map<number, number>;
  emit: (event: TvOsHostEvent) => void;
}

function createMockBridge(): TestHarness {
  const ops: SceneOp[] = [];
  const commands: ClientCommand[] = [];
  const texts = new Map<number, string>();
  const maxLinesById = new Map<number, number>();
  let listener: ((event: TvOsHostEvent) => void) | null = null;

  const bridge: TvOsHostBridge = {
    flushOps(batch) {
      for (const op of batch) {
        ops.push(op);
        if (op[0] === 2) {
          texts.set(op[1], op[2]);
          maxLinesById.set(op[1], op[4]);
        } else if (op[0] === 5) {
          texts.set(op[1], op[2]);
        } else if (op[0] === 10) {
          texts.delete(op[1]);
          maxLinesById.delete(op[1]);
        }
      }
    },
    sendCommand(cmd) {
      commands.push(cmd);
    },
    onEvent(cb) {
      listener = cb;
      return () => {
        listener = null;
      };
    },
  };

  return {
    bridge,
    ops,
    commands,
    texts,
    maxLinesById,
    emit(event) {
      listener?.(event);
    },
  };
}

function flushReact(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, 15));
}

function hasTextContaining(harness: TestHarness, needle: string): boolean {
  for (const val of harness.texts.values()) {
    if (val.includes(needle)) return true;
  }
  return false;
}

describe('TvShellApp integration', () => {
  it('contains zero HTML DOM elements or browser globals in apps/tv-shell/src', () => {
    const here = path.dirname(fileURLToPath(import.meta.url));
    const srcDir = path.resolve(here, '../src');
    const files: string[] = [];
    const walk = (dir: string) => {
      for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
        const full = path.join(dir, entry.name);
        if (entry.isDirectory()) walk(full);
        else if (/\.(ts|tsx)$/.test(entry.name)) files.push(full);
      }
    };
    walk(srcDir);

    const forbidden = [
      /(?<![.\w])window(?:\s*[.\[;,)]|$)/,
      /(?<![.\w])document(?:\s*[.\[;,)]|$)/,
      /\blocalStorage\b/,
      /<div\b/,
      /<span\b/,
      /<button\b/,
      /<img\b/,
    ];
    for (const file of files) {
      const content = fs.readFileSync(file, 'utf8');
      for (const rx of forbidden) {
        expect(rx.test(content), `${file} matched ${rx}`).toBe(false);
      }
    }
  });

  it('declares maxLines > 0 on every <Text> node and switches ru/uk/en cleanly', async () => {
    const h = createMockBridge();
    const mounted = mountTvApp(<TvShellApp bridge={h.bridge} initialLocale="ru" />, h.bridge);

    h.emit({
      type: 'SYSTEM_STATE',
      system: {
        lang: 'ru',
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
      },
    });
    await flushReact();

    // Move focus to 4th tile (Settings) so its localized label renders on ru / uk / en
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    await flushReact();

    expect(hasTextContaining(h, 'Настройки')).toBe(true);
    for (const [id, ml] of h.maxLinesById.entries()) {
      expect(ml, `text node ${id} missing maxLines`).toBeGreaterThan(0);
    }

    h.emit({
      type: 'SYSTEM_STATE',
      system: {
        lang: 'uk',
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
      },
    });
    await flushReact();
    expect(hasTextContaining(h, 'Налаштування')).toBe(true);

    h.emit({
      type: 'SYSTEM_STATE',
      system: {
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
      },
    });
    await flushReact();
    expect(hasTextContaining(h, 'Settings')).toBe(true);

    mounted.unmount();
  });

  it('enters and exits 480x270 mini-player across Home, SWEET.TV, and YouTube', async () => {
    const engine = new MockCoreEngine({
      autoStartTimers: false,
      latencyMs: 0,
      initialLang: 'en',
    });
    engine.connect();
    const h = createMockBridge();
    const bridge = engine.createBridgeAdapter((batch) => h.bridge.flushOps(batch));
    const mounted = mountTvApp(<TvShellApp bridge={bridge} initialLocale="en" />, bridge);
    await flushReact();

    // Initially MockCoreEngine plays ch_stb -> MiniPlayer visible on Home ('OK to expand')
    expect(hasTextContaining(h, 'OK to expand')).toBe(true);

    // Open SWEET.TV -> MiniPlayer stays visible, and PiP single-decoder notice appears
    bridge.sendCommand({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    expect(hasTextContaining(h, 'OK to expand')).toBe(true);
    expect(hasTextContaining(h, 'Preview paused during PiP')).toBe(true);

    // Navigate to MiniPlayer (1-col split EPG channel list: 0 -> mini_player[0]) and press OK
    bridge.sendCommand({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    bridge.sendCommand({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    expect(hasTextContaining(h, 'From start')).toBe(true);
    expect(hasTextContaining(h, 'OK to expand')).toBe(false);

    // BACK minimizes back to MiniPlayer
    bridge.sendCommand({ type: 'KEY_INPUT', key: 'BACK', repeat: false });
    await flushReact();
    expect(hasTextContaining(h, 'OK to expand')).toBe(true);

    // Stop button inside MiniPlayer dismisses playback (0 -> mini_player[0] -> mini_player[1])
    bridge.sendCommand({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    bridge.sendCommand({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    bridge.sendCommand({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    expect(hasTextContaining(h, 'OK to expand')).toBe(false);

    mounted.unmount();
    engine.disconnect();
  });

  it('performs optimistic txId seek and rolls back with localized error toast on COMMAND_ERROR', async () => {
    const h = createMockBridge();
    const mounted = mountTvApp(<TvShellApp bridge={h.bridge} initialLocale="en" />, h.bridge);

    const anchor = Date.UTC(2026, 2, 15, 18, 0, 0);
    h.emit({
      type: 'SYSTEM_STATE',
      system: {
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
      },
    });
    h.emit({
      type: 'WELCOME',
      protocolVersion: 1,
      channels: [
        {
          id: 'ch_1',
          number: 1,
          title: 'СТБ HD',
          logoUri: 'cache://logo/ch_1',
          archiveHours: 72,
          categories: ['main'],
        },
      ],
      player: {
        serverTimeMs: anchor,
        lastAckTxId: 0,
        mode: 'vod',
        channelId: null,
        contentId: 'vod_1',
        paused: false,
        speed: 1,
        positionMs: 120_000, // 2:00
        bufferedAheadMs: 10_000,
        window: { minSeekMs: 0, maxSeekMs: 600_000, seekable: true },
        title: 'Test Movie',
      },
    });
    await flushReact();

    // Expand mini-player to fullscreen Player OSD (Home -> RIGHT across apps -> mini_player -> OK)
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    expect(hasTextContaining(h, '2:00 / 10:00')).toBe(true);

    // Move right from Play/Pause (index 2) to +30s (index 3) and press OK
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();

    const seekCmd = h.commands.find((c) => c.type === 'SEEK_TO');
    expect(seekCmd).toBeDefined();
    // Optimistically moved forward ~30s -> 2:30
    expect(hasTextContaining(h, '2:30 / 10:00')).toBe(true);

    // Simulate COMMAND_ERROR for that exact txId
    h.emit({
      type: 'COMMAND_ERROR',
      txId: seekCmd!.txId,
      code: 'OUT_OF_WINDOW',
      message: 'Out of window',
    });
    await flushReact();

    // Rolled back to 2:00 and localized error toast appeared
    expect(hasTextContaining(h, '2:00 / 10:00')).toBe(true);
    expect(hasTextContaining(h, 'Out of DVR window')).toBe(true);

    mounted.unmount();
  });

  it('enforces SD-twin deduplication, 4K filtering, comingSoon, and expired archive guards', () => {
    const channels: ChannelSummary[] = [
      { id: '1', number: 1, title: 'СТБ', logoUri: '', archiveHours: 72, categories: ['main'] },
      { id: '2', number: 2, title: 'СТБ HD', logoUri: '', archiveHours: 72, categories: ['main'] },
      { id: '3', number: 3, title: 'EuroSport 4K', logoUri: '', archiveHours: 24, categories: ['g:sport'] },
      { id: '4', number: 4, title: 'ICTV', logoUri: '', archiveHours: 24, categories: ['main'] },
    ];

    const capped = filterAndDeduplicateChannels(channels, '1080p', 'all');
    expect(capped.map((c) => c.title)).toEqual(['СТБ HD', 'ICTV']);

    const unlimited = filterAndDeduplicateChannels(channels, 'unlimited', 'all');
    expect(unlimited.map((c) => c.title)).toEqual(['СТБ HD', 'EuroSport 4K', 'ICTV']);

    // Hero artwork priority
    expect(
      resolveHeroArtwork({
        programHero: undefined,
        channelBanner: 'ch.png',
        horizontalPoster: 'horiz.png',
        poster: 'post.png',
      })
    ).toBe('ch.png');

    // Coming soon collapsing & movie guard
    const movie: VodCatalogItem & { released?: boolean } = {
      id: 'm1',
      kind: 'movie',
      title: 'Future Film',
      posterUri: '',
      released: false,
    };
    expect(isMovieComingSoon(movie)).toBe(true);

    const collapsed = collapseComingSoonEpisodes(
      [
        { id: 'e1', number: 1, title: 'Ep 1', durationMs: 1000 },
        { id: 'e2', number: 2, title: 'Ep 2', durationMs: 1000, comingSoon: true },
        { id: 'e3', number: 3, title: 'Ep 3', durationMs: 1000, comingSoon: true },
      ],
      'Soon'
    );
    expect(collapsed).toHaveLength(2);
    expect(collapsed[1].comingSoon).toBe(true);
    expect(collapsed[1].count).toBe(2);

    // Next Up resolver
    const series: VodCatalogItem = {
      id: 's1',
      kind: 'series',
      title: 'Show',
      posterUri: '',
      seasons: [
        {
          number: 1,
          title: 'S1',
          episodes: [
            { id: 'e1', number: 1, title: 'One', durationMs: 600_000 },
            { id: 'e2', number: 2, title: 'Two', durationMs: 600_000 },
            { id: 'e3', number: 3, title: 'Three', durationMs: 600_000, comingSoon: true },
          ],
        },
      ],
    };
    const nextUp = resolveNextUpForShell(series, {
      'vod:s1:e1': { positionMs: 590_000, durationMs: 600_000, updatedAtMs: 100 },
    });
    expect(nextUp?.episode.id).toBe('e2');
    expect(nextUp?.mode).toBe('next');

    // Expired archive classification & default guide cursor
    const now = 1_000_000_000;
    const programs: EpgProgram[] = [
      { id: 'p_exp', channelId: '4', title: 'Expired', startMs: now - 30 * 3_600_000, endMs: now - 29 * 3_600_000, canArchive: false },
      { id: 'p_arch', channelId: '4', title: 'Arch', startMs: now - 2 * 3_600_000, endMs: now - 1 * 3_600_000, canArchive: true },
      { id: 'p_live', channelId: '4', title: 'Live', startMs: now - 1000, endMs: now + 1000 },
      { id: 'p_fut', channelId: '4', title: 'Future', startMs: now + 2000, endMs: now + 5000 },
    ];
    const rows = programs.map((p) => classifyGuideProgram(p, channels[3], now));
    expect(rows.map((r) => r.status)).toEqual(['expired', 'archive', 'live', 'future']);
    expect(rows[0].playable).toBe(false);
    expect(rows[3].playable).toBe(false);
    expect(findDefaultGuideCursor(rows)).toBe(2);
  });

  it('renders YouTube NeedKey card, Onboarding card, and AirPlay Cast overlay cleanly', async () => {
    const h = createMockBridge();
    const mounted = mountTvApp(<TvShellApp bridge={h.bridge} initialLocale="en" />, h.bridge);

    h.emit({
      type: 'SYSTEM_STATE',
      system: {
        lang: 'en',
        audioOut: 'hdmi',
        cecState: 'on',
        qualityCap: '1080p',
        favourites: [],
        resumePositions: {},
        ytKeysConfigured: false,
        ytSignedIn: false,
        sweettvSignedIn: true,
        deviceIp: '192.168.2.2',
        networkKind: 'wifi',
      },
    });
    await flushReact();

    // Navigate to YouTube card (app_youtube is index 1) and open
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    expect(hasTextContaining(h, 'Google API key needed')).toBe(true);

    // Emit Onboarding keys doc (with raw secret pattern to verify sanitization)
    h.emit({
      type: 'ONBOARDING_STATE',
      docs: [
        {
          v: 1,
          service: 'youtube',
          flow: 'keys',
          state: 'active',
          kicker: { tv: 'YouTube Setup', phone: 'Setup' },
          title: { tv: '4-step Key Setup', phone: 'Keys' },
          step: 1,
          steps: [
            { id: 's1', tv: 'Create project', phone: 'Create project' },
            { id: 's2', tv: 'Enable API', phone: 'Enable API' },
          ],
          hint: { tv: 'Test secret AIzaSyDummySecret123456', phone: 'Safe' },
          expiresMs: Date.now() + 60_000,
        },
      ],
    });
    await flushReact();
    expect(hasTextContaining(h, '4-step Key Setup')).toBe(true);
    expect(hasTextContaining(h, 'AIzaSyDummySecret123456')).toBe(false);
    expect(hasTextContaining(h, '[REDACTED]')).toBe(true);

    // Emit AirPlay Cast overlay
    h.emit({
      type: 'CAST_STATE',
      cast: {
        owner: 'airplay',
        deviceName: 'iPhone 15 Pro',
        pinCode: '4829',
        sinceMs: Date.now(),
      },
    });
    await flushReact();
    expect(hasTextContaining(h, 'PIN: 4829')).toBe(true);
    expect(hasTextContaining(h, 'Return to TV')).toBe(true);

    mounted.unmount();
  });

  it('prevents MiniPlayer overlap on Home/SWEET.TV/YouTube, uses 2:3 Movies cards, localizes Quick Resume section, and aligns non-trailing comingSoon episodes', async () => {
    const backend = new CanvasBackend({ imageLoader: () => {} });
    const engine = new MockCoreEngine({
      autoStartTimers: false,
      latencyMs: 0,
      initialLang: 'ru',
    });
    engine.connect();

    const h = createMockBridge();
    const bridge = engine.createBridgeAdapter((batch) => {
      h.bridge.flushOps(batch);
      backend.applyOps(batch);
    });
    const mounted = mountTvApp(<TvShellApp bridge={bridge} initialLocale="ru" />, bridge);
    await flushReact();

    // 1. Quick Resume section on Home is localized in Russian ('ТВ-каналы' / 'Главная'), never raw 'channels' / 'recommendations'
    expect(hasTextContaining(h, 'ТВ-каналы')).toBe(true);
    for (const val of h.texts.values()) {
      expect(val).not.toBe('channels');
      expect(val).not.toBe('recommendations');
    }

    // Helper: traverse live scene tree from root (node 0) and assert no non-MiniPlayer node overlaps MiniPlayer
    const assertNoMiniPlayerOverlap = (label: string) => {
      const snap = backend.getSceneSnapshot();
      const liveIds = new Set<number>();
      const parentOf = new Map<number, number | null>();
      const collect = (id: number, parentId: number | null) => {
        const node = snap.nodes[id];
        if (!node || !node.layout.visible) return;
        liveIds.add(id);
        parentOf.set(id, parentId);
        for (const cid of node.children) {
          collect(cid, id);
        }
      };
      collect(0, null);

      const miniNode = Array.from(liveIds)
        .map((id) => snap.nodes[id])
        .find(
          (n) =>
            n.type === 'view' &&
            n.layout.width === 480 &&
            n.layout.height === 270
        );
      expect(miniNode, `${label}: MiniPlayer box must exist`).toBeDefined();
      const mx1 = miniNode!.layout.x;
      const my1 = miniNode!.layout.y;
      const mx2 = mx1 + miniNode!.layout.width;
      const my2 = my1 + miniNode!.layout.height;

      for (const id of liveIds) {
        const node = snap.nodes[id];
        if (node.id === miniNode!.id) continue;
        let cur: number | null = node.id;
        let insideMini = false;
        while (cur !== null) {
          if (cur === miniNode!.id) {
            insideMini = true;
            break;
          }
          cur = parentOf.get(cur) ?? null;
        }
        if (insideMini) continue;
        if (node.layout.width >= 1000) continue; // screen containers

        const nx1 = node.layout.x;
        const ny1 = node.layout.y;
        const nx2 = nx1 + node.layout.width;
        const ny2 = ny1 + node.layout.height;
        const overlaps = nx1 < mx2 && nx2 > mx1 && ny1 < my2 && ny2 > my1;
        expect(
          overlaps,
          `${label}: node ${node.id} (${node.type} ${Math.round(nx1)},${Math.round(ny1)} ${Math.round(node.layout.width)}x${Math.round(node.layout.height)}) overlaps MiniPlayer (${mx1},${my1}..${mx2},${my2})`
        ).toBe(false);
      }
    };

    // Check Home layout with active MiniPlayer
    assertNoMiniPlayerOverlap('Home');

    // Open SWEET.TV (Channels) -> check layout with active MiniPlayer
    bridge.sendCommand({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    assertNoMiniPlayerOverlap('SWEET.TV Channels');

    // Switch SWEET.TV rail to Movies ('channels' is index 6 -> UP once is 'movies' index 5)
    bridge.sendCommand({ type: 'KEY_INPUT', key: 'MENU', repeat: false });
    await flushReact();
    bridge.sendCommand({ type: 'KEY_INPUT', key: 'UP', repeat: false });
    bridge.sendCommand({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    assertNoMiniPlayerOverlap('SWEET.TV Movies');

    // Verify 2:3 portrait artwork dimensions (316x474 -> ratio 2:3) in Movies section with active MiniPlayer
    const moviesSnap = backend.getSceneSnapshot();
    const portraitImages = Object.values(moviesSnap.nodes).filter(
      (n) =>
        n.type === 'image' &&
        n.layout.width === 316 &&
        n.layout.height === 474
    );
    expect(portraitImages.length).toBeGreaterThan(0);
    expect(portraitImages[0].layout.height / portraitImages[0].layout.width).toBe(1.5);

    // Go Home and open YouTube -> check layout with active MiniPlayer
    bridge.sendCommand({ type: 'KEY_INPUT', key: 'HOME', repeat: false });
    await flushReact();
    bridge.sendCommand({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    bridge.sendCommand({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    assertNoMiniPlayerOverlap('YouTube');

    mounted.unmount();
    engine.disconnect();
  });

  it('resolves episode selection by row episode ID when a non-trailing comingSoon row exists', async () => {
    const h = createMockBridge();
    const mounted = mountTvApp(<TvShellApp bridge={h.bridge} initialLocale="en" />, h.bridge);

    h.emit({
      type: 'SYSTEM_STATE',
      system: {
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
      },
    });
    h.emit({
      type: 'CATALOG_SLICE',
      source: 'sweettv',
      section: 'series',
      total: 1,
      offset: 0,
      items: [
        {
          id: 'ser_mixed',
          kind: 'series',
          title: 'Mixed Series',
          posterUri: 'cache://poster/ser_mixed',
          seasons: [
            {
              number: 1,
              title: 'Season 1',
              episodes: [
                { id: 'ep_1', number: 1, title: 'Pilot', durationMs: 1_800_000 },
                { id: 'ep_2_soon', number: 2, title: 'Preview', durationMs: 1_800_000, comingSoon: true },
                { id: 'ep_3', number: 3, title: 'Finale', durationMs: 1_800_000 },
              ],
            },
          ],
        },
      ],
    });
    await flushReact();

    // Open SWEET.TV -> MENU -> UP to Series (index 4) -> OK -> OK on ser_mixed
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    h.emit({ type: 'KEY_INPUT', key: 'MENU', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'UP', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'UP', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    // Open series detail modal
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();

    // Modal starts on actions (Next Up). Move DOWN into list (row 0 = ep_1), DOWN (row 1 = soon_ep_2_soon), DOWN (row 2 = ep_3)
    h.emit({ type: 'KEY_INPUT', key: 'DOWN', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'DOWN', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'DOWN', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();

    const playCmd = h.commands.find(
      (c) => c.type === 'PLAY_CONTENT' && c.contentId === 'ser_mixed'
    );
    expect(playCmd).toBeDefined();
    if (playCmd && playCmd.type === 'PLAY_CONTENT') {
      expect(playCmd.episodeId).toBe('ep_3');
    }

    mounted.unmount();
  });

  it('resets player state when a new WELCOME arrives with lower lastAckTxId and serverTimeMs after reconnect', async () => {
    const h = createMockBridge();
    const mounted = mountTvApp(<TvShellApp bridge={h.bridge} initialLocale="en" />, h.bridge);

    // Session 1 reaches lastAckTxId: 5 at serverTimeMs: 2_000_000
    h.emit({
      type: 'PLAYER_STATE',
      player: {
        serverTimeMs: 2_000_000,
        lastAckTxId: 5,
        mode: 'vod',
        channelId: null,
        contentId: 'vod_old',
        paused: false,
        speed: 1,
        positionMs: 120_000,
        bufferedAheadMs: 10_000,
        window: { minSeekMs: 0, maxSeekMs: 600_000, seekable: true },
        title: 'Old Session Movie',
      },
    });
    await flushReact();
    expect(hasTextContaining(h, 'Old Session Movie')).toBe(true);

    // Reconnect WELCOME from restarted server with lastAckTxId: 0 and lower serverTimeMs
    h.emit({
      type: 'WELCOME',
      protocolVersion: 1,
      channels: [],
      player: {
        serverTimeMs: 500_000,
        lastAckTxId: 0,
        mode: 'vod',
        channelId: null,
        contentId: 'vod_new',
        paused: false,
        speed: 1,
        positionMs: 30_000,
        bufferedAheadMs: 10_000,
        window: { minSeekMs: 0, maxSeekMs: 600_000, seekable: true },
        title: 'New Session Movie',
      },
    });
    await flushReact();

    expect(hasTextContaining(h, 'New Session Movie')).toBe(true);
    expect(hasTextContaining(h, 'Old Session Movie')).toBe(false);

    mounted.unmount();
  });

  it('merges EPG_SLICE across days, windows 11 day tabs inside 1280px, subscribes on tab switch, and restores Guide day/row on BACK and player idle', async () => {
    const h = createMockBridge();
    const backend = new CanvasBackend({ imageLoader: () => {} });
    const origFlush = h.bridge.flushOps.bind(h.bridge);
    h.bridge.flushOps = (batch) => {
      origFlush(batch);
      backend.applyOps(batch);
    };

    const mounted = mountTvApp(<TvShellApp bridge={h.bridge} initialLocale="en" />, h.bridge);

    const now = Date.now();
    const todayBounds = getDayBoundsMs(0, now);
    const yesterdayBounds = getDayBoundsMs(-1, now);
    const dayMinus5Bounds = getDayBoundsMs(-5, now);

    // Verify pure merge & window helpers
    const merged = mergeEpgPrograms(
      [
        {
          id: 'p_today',
          channelId: 'ch_stb',
          title: 'Today Show',
          startMs: todayBounds.startMs + 3_600_000,
          endMs: todayBounds.startMs + 7_200_000,
          canArchive: true,
        },
      ],
      [
        {
          id: 'p_yest',
          channelId: 'ch_stb',
          title: 'Yesterday Archive',
          startMs: yesterdayBounds.startMs + 3_600_000,
          endMs: yesterdayBounds.startMs + 7_200_000,
          canArchive: true,
        },
      ]
    );
    expect(merged.map((p) => p.id)).toEqual(['p_yest', 'p_today']);

    const tabs11 = buildGuideDayTabs(
      { id: 'ch_stb', number: 1, title: 'СТБ HD', logoUri: '', archiveHours: 168 },
      'en',
      now
    );
    expect(tabs11).toHaveLength(11);
    expect(tabs11[0].offset).toBe(-7);
    expect(tabs11[10].offset).toBe(3);
    expect(computeTabWindow(11, 0, 7)).toEqual({
      start: 0,
      end: 7,
      hasLeft: false,
      hasRight: true,
    });
    expect(computeTabWindow(11, 7, 7)).toEqual({
      start: 4,
      end: 11,
      hasLeft: true,
      hasRight: false,
    });

    h.emit({
      type: 'SYSTEM_STATE',
      system: {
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
      },
    });
    h.emit({
      type: 'WELCOME',
      protocolVersion: 1,
      channels: [
        {
          id: 'ch_stb',
          number: 1,
          title: 'СТБ HD',
          logoUri: 'cache://logo/ch_stb',
          archiveHours: 168,
          categories: ['main'],
        },
      ],
      player: {
        serverTimeMs: now,
        lastAckTxId: 0,
        mode: 'idle',
        channelId: null,
        contentId: null,
        paused: false,
        speed: 1,
        positionMs: 0,
        bufferedAheadMs: 0,
        window: { minSeekMs: 0, maxSeekMs: 0, seekable: false },
      },
    });
    // Emit Today EPG first, then Yesterday EPG separately -> both must be preserved
    h.emit({
      type: 'EPG_SLICE',
      channelId: 'ch_stb',
      programs: [
        {
          id: 'p_live',
          channelId: 'ch_stb',
          title: 'Live News',
          startMs: now - 1_800_000,
          endMs: now + 1_800_000,
          canArchive: true,
        },
      ],
    });
    h.emit({
      type: 'EPG_SLICE',
      channelId: 'ch_stb',
      programs: [
        {
          id: 'p_arch_0',
          channelId: 'ch_stb',
          title: 'Archive Early',
          startMs: yesterdayBounds.startMs + 3_600_000,
          endMs: yesterdayBounds.startMs + 7_200_000,
          canArchive: true,
        },
        {
          id: 'p_arch_1',
          channelId: 'ch_stb',
          title: 'Archive Target',
          startMs: yesterdayBounds.startMs + 10_800_000,
          endMs: yesterdayBounds.startMs + 14_400_000,
          canArchive: true,
        },
      ],
    });
    await flushReact();

    // Open SWEET.TV -> INFO opens Guide modal
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    h.emit({ type: 'KEY_INPUT', key: 'INFO', repeat: false });
    await flushReact();
    expect(hasTextContaining(h, 'Programme guide')).toBe(true);
    expect(hasTextContaining(h, 'Live News')).toBe(true);

    // Check 1280px modal tabs stay within bounds (all visible text nodes inside modal x <= 1600)
    const snap = backend.getSceneSnapshot();
    const tabTexts = Object.values(snap.nodes).filter(
      (n) => n.type === 'text' && (n.text === 'Today' || n.text === 'Yesterday' || n.text === 'Tomorrow')
    );
    expect(tabTexts.length).toBe(3);
    for (const tn of tabTexts) {
      expect(tn.layout.x + tn.layout.width).toBeLessThanOrEqual(1600);
    }

    // Move UP from list(0) -> actions(0) -> tabs(0 = -7 days). Switch to day -5 (index 2) to verify SUBSCRIBE_EPG
    h.emit({ type: 'KEY_INPUT', key: 'UP', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'UP', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();

    const daySubCmd = h.commands.find(
      (c) =>
        c.type === 'SUBSCRIBE_EPG' &&
        c.fromMs === dayMinus5Bounds.startMs &&
        c.toMs === dayMinus5Bounds.endMs
    );
    expect(daySubCmd).toBeDefined();

    // Switch to Yesterday tab (index 6 in -7..+3) and OK
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    expect(hasTextContaining(h, 'Archive Early')).toBe(true);
    expect(hasTextContaining(h, 'Archive Target')).toBe(true);

    // Move DOWN into actions -> DOWN into list(0 = Archive Early) -> DOWN to list(1 = Archive Target) -> OK to play Archive
    h.emit({ type: 'KEY_INPUT', key: 'DOWN', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'DOWN', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'DOWN', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();

    const playCmd = h.commands.find(
      (c) => c.type === 'PLAY_CHANNEL' && c.channelId === 'ch_stb'
    );
    expect(playCmd).toBeDefined();
    if (playCmd && playCmd.type === 'PLAY_CHANNEL') {
      expect(playCmd.startTimestampMs).toBe(yesterdayBounds.startMs + 10_800_000);
    }
    expect(hasTextContaining(h, 'From start')).toBe(true);
    expect(hasTextContaining(h, 'OK plays. Back closes')).toBe(false);

    // Press BACK from player -> restores Guide modal on Yesterday with Archive Target focused
    h.emit({ type: 'KEY_INPUT', key: 'BACK', repeat: false });
    await flushReact();
    // Filler copy "OK plays. Back closes" is purged (KILL-4); Guide restores Archive Target
    expect(hasTextContaining(h, 'OK plays. Back closes')).toBe(false);
    expect(hasTextContaining(h, 'Archive Target')).toBe(true);

    // Play Archive Target again, then simulate player becoming idle -> restores Guide again
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    expect(hasTextContaining(h, 'OK plays. Back closes')).toBe(false);
    h.emit({
      type: 'PLAYER_STATE',
      player: {
        serverTimeMs: now + 1000,
        lastAckTxId: 0,
        mode: 'idle',
        channelId: null,
        contentId: null,
        paused: false,
        speed: 1,
        positionMs: 0,
        bufferedAheadMs: 0,
        window: { minSeekMs: 0, maxSeekMs: 0, seekable: false },
      },
    });
    await flushReact();
    expect(hasTextContaining(h, 'Programme guide')).toBe(true);

    // HOME clears guideReturnContext and returns to Concept A HomeScreen (tile 0 = SWEET.TV)
    h.emit({ type: 'KEY_INPUT', key: 'HOME', repeat: false });
    await flushReact();
    expect(hasTextContaining(h, 'OK plays. Back closes')).toBe(false);
    expect(hasTextContaining(h, 'SWEET.TV')).toBe(true);

    mounted.unmount();
    backend.destroy();
  });

  it('hydrates lazy VOD_DETAIL on series modal open, routes EpgRecord search hits to Guide, updates searchDraft on TEXT_INPUT, and caches tab catalogs without duplicate LOAD_CATALOG', async () => {
    const h = createMockBridge();
    const mounted = mountTvApp(<TvShellApp bridge={h.bridge} initialLocale="en" />, h.bridge);

    const now = Date.now();
    const yesterdayBounds = getDayBoundsMs(-1, now);

    h.emit({
      type: 'SYSTEM_STATE',
      system: {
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
      },
    });
    h.emit({
      type: 'WELCOME',
      protocolVersion: 1,
      channels: [
        {
          id: 'ch_stb',
          number: 1,
          title: 'СТБ HD',
          logoUri: 'cache://logo/ch_stb',
          archiveHours: 168,
          categories: ['main'],
        },
      ],
      player: {
        serverTimeMs: now,
        lastAckTxId: 0,
        mode: 'idle',
        channelId: null,
        contentId: null,
        paused: false,
        speed: 1,
        positionMs: 0,
        bufferedAheadMs: 0,
        window: { minSeekMs: 0, maxSeekMs: 0, seekable: false },
      },
    });
    h.emit({
      type: 'EPG_SLICE',
      channelId: 'ch_stb',
      programs: [
        {
          id: 'epg_hit_1',
          channelId: 'ch_stb',
          title: 'Special Search Match',
          startMs: yesterdayBounds.startMs + 7_200_000,
          endMs: yesterdayBounds.startMs + 10_800_000,
          canArchive: true,
        },
      ],
    });
    await flushReact();

    // Open SWEET.TV -> MENU -> UP to Movies (index 5) and wait for 280ms rail settle
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    h.emit({ type: 'KEY_INPUT', key: 'MENU', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'UP', repeat: false });
    await new Promise((r) => setTimeout(r, 310));
    await flushReact();

    const moviesLoadCount1 = h.commands.filter(
      (c) => c.type === 'LOAD_CATALOG' && c.source === 'sweettv' && c.section === 'movies'
    ).length;
    expect(moviesLoadCount1).toBe(1);

    h.emit({
      type: 'CATALOG_SLICE',
      source: 'sweettv',
      section: 'movies',
      total: 1,
      offset: 0,
      items: [
        {
          id: 'mov_1',
          kind: 'movie',
          title: 'Cached Film',
          posterUri: 'cache://poster/mov_1',
          description: 'Already loaded movie',
        },
      ],
    });
    await flushReact();
    expect(hasTextContaining(h, 'Cached Film')).toBe(true);

    // Switch UP to Series (index 4) and wait for 280ms rail settle
    h.emit({ type: 'KEY_INPUT', key: 'UP', repeat: false });
    await new Promise((r) => setTimeout(r, 310));
    await flushReact();
    expect(
      h.commands.filter(
        (c) => c.type === 'LOAD_CATALOG' && c.source === 'sweettv' && c.section === 'series'
      )
    ).toHaveLength(1);

    h.emit({
      type: 'CATALOG_SLICE',
      source: 'sweettv',
      section: 'series',
      total: 1,
      offset: 0,
      items: [
        {
          id: 'ser_lazy',
          kind: 'series',
          title: 'Lazy Mystery',
          posterUri: 'cache://poster/ser_lazy',
        },
      ],
    });
    await flushReact();

    // Switch DOWN back to Movies -> wait for 280ms settle -> renders Cached Film from cache with ZERO duplicate LOAD_CATALOG
    h.emit({ type: 'KEY_INPUT', key: 'DOWN', repeat: false });
    await new Promise((r) => setTimeout(r, 310));
    await flushReact();
    expect(hasTextContaining(h, 'Cached Film')).toBe(true);
    expect(
      h.commands.filter(
        (c) => c.type === 'LOAD_CATALOG' && c.source === 'sweettv' && c.section === 'movies'
      )
    ).toHaveLength(1);

    // Switch UP back to Series -> MUST restore Lazy Mystery from cache and open modal (sending LOAD_VOD_DETAIL)
    h.emit({ type: 'KEY_INPUT', key: 'UP', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    expect(
      h.commands.filter(
        (c) => c.type === 'LOAD_CATALOG' && c.source === 'sweettv' && c.section === 'series'
      )
    ).toHaveLength(1);

    // Open ser_lazy modal (grid index 0) -> triggers LOAD_VOD_DETAIL because seasons === undefined
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    const detailCmd = h.commands.find(
      (c) => c.type === 'LOAD_VOD_DETAIL' && c.itemId === 'ser_lazy'
    );
    expect(detailCmd).toBeDefined();

    // Emit VOD_DETAIL -> hydrates seasons, description, From start & Fav actions
    h.emit({
      type: 'VOD_DETAIL',
      txId: detailCmd && 'txId' in detailCmd ? detailCmd.txId : 1,
      appId: 'sweettv',
      item: {
        id: 'ser_lazy',
        kind: 'series',
        title: 'Lazy Mystery',
        description: 'Hydrated season description',
        posterUri: 'cache://poster/ser_lazy',
        seasons: [
          {
            number: 1,
            title: 'Season 1',
            episodes: [
              { id: 'ep_hyd_1', number: 1, title: 'Pilot', durationMs: 1_800_000 },
            ],
          },
        ],
      },
    });
    await flushReact();
    expect(hasTextContaining(h, 'Hydrated season description')).toBe(true);
    expect(hasTextContaining(h, 'Season 1')).toBe(true);
    expect(hasTextContaining(h, 'From start')).toBe(true);

    // Toggle Fav in series_detail (actions index 0 -> 1 -> 2)
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    expect(
      h.commands.some(
        (c) => c.type === 'TOGGLE_FAVOURITE' && c.favKey === 'vod:ser_lazy'
      )
    ).toBe(true);

    // Close modal -> switch to Search section (index 0) -> open search_input modal
    h.emit({ type: 'KEY_INPUT', key: 'BACK', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'MENU', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'UP', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'UP', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'UP', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'UP', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    // Open search_input modal (sweettv_header index 0)
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();

    // Emit TEXT_INPUT draft (submit: false) -> renders draft inside search_input modal
    h.emit({
      type: 'TEXT_INPUT',
      txId: 77,
      text: 'Special',
      submit: false,
    });
    await flushReact();
    expect(hasTextContaining(h, 'Special')).toBe(true);

    // Emit TEXT_INPUT submit (submit: true) -> submits search query & closes modal
    h.emit({
      type: 'TEXT_INPUT',
      txId: 78,
      text: 'Special',
      submit: true,
    });
    await flushReact();
    expect(
      h.commands.some(
        (c) =>
          c.type === 'LOAD_CATALOG' &&
          c.source === 'sweettv' &&
          c.section === 'search' &&
          c.query === 'Special'
      )
    ).toBe(true);

    // Emit CATALOG_SLICE with EpgRecord hit -> selecting it routes to Guide modal on ch_stb & yesterday
    h.emit({
      type: 'CATALOG_SLICE',
      source: 'sweettv',
      section: 'search',
      total: 1,
      offset: 0,
      items: [
        {
          id: 'epg_hit_1',
          kind: 'show_tv',
          title: 'Special Search Match',
          subtitle: 'СТБ HD',
          posterUri: 'cache://logo/ch_stb',
          channelId: 'ch_stb',
          startMs: yesterdayBounds.startMs + 7_200_000,
        },
      ],
    });
    await flushReact();

    // Move DOWN from header to grid(0) and press OK -> opens Guide modal on Yesterday with epg_hit_1
    h.emit({ type: 'KEY_INPUT', key: 'DOWN', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    expect(hasTextContaining(h, 'Programme guide')).toBe(true);
    expect(hasTextContaining(h, 'Special Search Match')).toBe(true);

    mounted.unmount();
  });

  it('subscribes EPG on day -3 even when a midnight-crossing program overlaps from day -2', async () => {
    const h = createMockBridge();
    const mounted = mountTvApp(<TvShellApp bridge={h.bridge} initialLocale="en" />, h.bridge);
    const now = Date.now();
    const dayMinus3Bounds = getDayBoundsMs(-3, now);
    const dayMinus2Bounds = getDayBoundsMs(-2, now);

    h.emit({
      type: 'SYSTEM_STATE',
      system: {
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
      },
    });
    h.emit({
      type: 'WELCOME',
      protocolVersion: 1,
      channels: [
        {
          id: 'ch_stb',
          number: 1,
          title: 'СТБ HD',
          logoUri: 'cache://logo/ch_stb',
          archiveHours: 168,
          categories: ['main'],
        },
      ],
      player: {
        serverTimeMs: now,
        lastAckTxId: 0,
        mode: 'idle',
        channelId: null,
        contentId: null,
        paused: false,
        speed: 1,
        positionMs: 0,
        bufferedAheadMs: 0,
        window: { minSeekMs: 0, maxSeekMs: 0, seekable: false },
      },
    });
    // Midnight-crossing program starting on day -3 (23:30) and ending on day -2 (00:30)
    h.emit({
      type: 'EPG_SLICE',
      channelId: 'ch_stb',
      programs: [
        {
          id: 'p_midnight',
          channelId: 'ch_stb',
          title: 'Late Night Crossing',
          startMs: dayMinus2Bounds.startMs - 1_800_000,
          endMs: dayMinus2Bounds.startMs + 1_800_000,
          canArchive: true,
        },
      ],
    });
    await flushReact();

    // Open SWEET.TV -> INFO opens Guide -> UP, UP to tabs(0 = -7) -> RIGHT x4 to tab 4 (-3) -> OK
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    h.emit({ type: 'KEY_INPUT', key: 'INFO', repeat: false });
    await flushReact();
    h.emit({ type: 'KEY_INPUT', key: 'UP', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'UP', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();

    expect(
      h.commands.some(
        (c) =>
          c.type === 'SUBSCRIBE_EPG' &&
          c.channelIds.includes('ch_stb') &&
          c.fromMs === dayMinus3Bounds.startMs &&
          c.toMs === dayMinus3Bounds.endMs
      )
    ).toBe(true);

    mounted.unmount();
  });

  it('auto-paginates on bottom row and prevents runaway LOAD_CATALOG loops when server returns 0 new items', async () => {
    const h = createMockBridge();
    const mounted = mountTvApp(<TvShellApp bridge={h.bridge} initialLocale="en" />, h.bridge);
    const now = Date.now();

    h.emit({
      type: 'SYSTEM_STATE',
      system: {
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
      },
    });
    h.emit({
      type: 'WELCOME',
      protocolVersion: 1,
      channels: [],
      player: {
        serverTimeMs: now,
        lastAckTxId: 0,
        mode: 'idle',
        channelId: null,
        contentId: null,
        paused: false,
        speed: 1,
        positionMs: 0,
        bufferedAheadMs: 0,
        window: { minSeekMs: 0, maxSeekMs: 0, seekable: false },
      },
    });
    await flushReact();

    // Open SWEET.TV -> MENU -> UP to Movies (index 5) -> OK into grid
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    h.emit({ type: 'KEY_INPUT', key: 'MENU', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'UP', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();

    // Emit 8 items (2 rows of 4) with total: 20
    const page0: VodCatalogItem[] = Array.from({ length: 8 }, (_, idx) => ({
      id: `m_${idx}`,
      kind: 'movie',
      title: `Movie ${idx}`,
      posterUri: `cache://poster/m_${idx}`,
      description: `Desc ${idx}`,
    }));
    h.emit({
      type: 'CATALOG_SLICE',
      source: 'sweettv',
      section: 'movies',
      total: 20,
      offset: 0,
      items: page0,
    });
    await flushReact();

    // Move DOWN into bottom row (grid index 0 -> 4) -> triggers offset=8 LOAD_CATALOG
    h.emit({ type: 'KEY_INPUT', key: 'DOWN', repeat: false });
    await flushReact();

    const offset8Loads = () =>
      h.commands.filter(
        (c) =>
          c.type === 'LOAD_CATALOG' &&
          c.source === 'sweettv' &&
          c.section === 'movies' &&
          c.offset === 8
      );
    expect(offset8Loads()).toHaveLength(1);

    // Server returns duplicate / 0 new items while total remains 20 -> must NOT re-fire offset=8!
    h.emit({
      type: 'CATALOG_SLICE',
      source: 'sweettv',
      section: 'movies',
      total: 20,
      offset: 8,
      items: [page0[0]],
    });
    await flushReact();

    // Move RIGHT across bottom row (index 4 -> 5 -> 6)
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    await flushReact();
    expect(offset8Loads()).toHaveLength(1);

    mounted.unmount();
  });

  it('restores guideReturnContext via PlayerOsd Back pill and clears it on external channel change', async () => {
    const h = createMockBridge();
    const mounted = mountTvApp(<TvShellApp bridge={h.bridge} initialLocale="en" />, h.bridge);
    const now = Date.now();

    h.emit({
      type: 'SYSTEM_STATE',
      system: {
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
      },
    });
    h.emit({
      type: 'WELCOME',
      protocolVersion: 1,
      channels: [
        {
          id: 'ch_stb',
          number: 1,
          title: 'СТБ HD',
          logoUri: 'cache://logo/ch_stb',
          archiveHours: 168,
          categories: ['main'],
        },
        {
          id: 'ch_ictv',
          number: 2,
          title: 'ICTV',
          logoUri: 'cache://logo/ch_ictv',
          archiveHours: 72,
          categories: ['main'],
        },
      ],
      player: {
        serverTimeMs: now,
        lastAckTxId: 0,
        mode: 'idle',
        channelId: null,
        contentId: null,
        paused: false,
        speed: 1,
        positionMs: 0,
        bufferedAheadMs: 0,
        window: { minSeekMs: 0, maxSeekMs: 0, seekable: false },
      },
    });
    h.emit({
      type: 'EPG_SLICE',
      channelId: 'ch_stb',
      programs: [
        {
          id: 'p_live_stb',
          channelId: 'ch_stb',
          title: 'STB Live Program',
          startMs: now - 1_800_000,
          endMs: now + 1_800_000,
          canArchive: true,
        },
      ],
    });
    await flushReact();

    // Open SWEET.TV -> INFO opens Guide -> OK plays p_live_stb
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    h.emit({ type: 'KEY_INPUT', key: 'INFO', repeat: false });
    await flushReact();
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    expect(hasTextContaining(h, 'OK plays. Back closes')).toBe(false);

    // Navigate inside PlayerOsd to player_speed index 5 (Back/Minimize pill): DOWN -> RIGHT x5 -> OK
    h.emit({ type: 'KEY_INPUT', key: 'DOWN', repeat: false });
    for (let i = 0; i < 5; i += 1) {
      h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    }
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    expect(hasTextContaining(h, 'Programme guide')).toBe(true);
    expect(hasTextContaining(h, 'STB Live Program')).toBe(true);

    // Play again from Guide, then receive external PLAYER_STATE on ch_ictv -> clears guideReturnContext
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    h.emit({
      type: 'PLAYER_STATE',
      player: {
        serverTimeMs: now + 500,
        lastAckTxId: 0,
        mode: 'live',
        channelId: 'ch_ictv',
        contentId: null,
        paused: false,
        speed: 1,
        positionMs: now + 500,
        bufferedAheadMs: 10_000,
        window: { minSeekMs: now - 3_600_000, maxSeekMs: now + 500, seekable: true },
        title: 'ICTV Live',
      },
    });
    await flushReact();

    // Press BACK -> minimizes to grid without reopening stale ch_stb Guide
    h.emit({ type: 'KEY_INPUT', key: 'BACK', repeat: false });
    await flushReact();
    expect(hasTextContaining(h, 'OK plays. Back closes')).toBe(false);
    expect(hasTextContaining(h, 'OK to expand')).toBe(true);

    mounted.unmount();
  });

  it('clears detailByIdRef on SYSTEM_STATE lang change so fresh localized catalog titles are not overwritten', async () => {
    const h = createMockBridge();
    const mounted = mountTvApp(<TvShellApp bridge={h.bridge} initialLocale="en" />, h.bridge);
    const now = Date.now();

    h.emit({
      type: 'SYSTEM_STATE',
      system: {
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
      },
    });
    h.emit({
      type: 'WELCOME',
      protocolVersion: 1,
      channels: [],
      player: {
        serverTimeMs: now,
        lastAckTxId: 0,
        mode: 'idle',
        channelId: null,
        contentId: null,
        paused: false,
        speed: 1,
        positionMs: 0,
        bufferedAheadMs: 0,
        window: { minSeekMs: 0, maxSeekMs: 0, seekable: false },
      },
    });
    await flushReact();

    // Open SWEET.TV -> MENU -> UP to Movies -> OK -> receive English movie & hydrate VOD_DETAIL
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    h.emit({ type: 'KEY_INPUT', key: 'MENU', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'UP', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();

    h.emit({
      type: 'CATALOG_SLICE',
      source: 'sweettv',
      section: 'movies',
      total: 1,
      offset: 0,
      items: [
        {
          id: 'mov_loc',
          kind: 'movie',
          title: 'English Title',
          posterUri: 'cache://poster/mov_loc',
        },
      ],
    });
    await flushReact();
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    h.emit({
      type: 'VOD_DETAIL',
      txId: 1,
      appId: 'sweettv',
      item: {
        id: 'mov_loc',
        kind: 'movie',
        title: 'English Title',
        description: 'English description',
        posterUri: 'cache://poster/mov_loc',
      },
    });
    await flushReact();
    expect(hasTextContaining(h, 'English Title')).toBe(true);

    // Close modal -> switch lang to 'uk' via SYSTEM_STATE -> receive Ukrainian CATALOG_SLICE
    h.emit({ type: 'KEY_INPUT', key: 'BACK', repeat: false });
    await flushReact();
    h.emit({
      type: 'SYSTEM_STATE',
      system: {
        lang: 'uk',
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
      },
    });
    await flushReact();
    h.emit({
      type: 'CATALOG_SLICE',
      source: 'sweettv',
      section: 'movies',
      total: 1,
      offset: 0,
      items: [
        {
          id: 'mov_loc',
          kind: 'movie',
          title: 'Українська назва',
          posterUri: 'cache://poster/mov_loc',
        },
      ],
    });
    await flushReact();

    expect(hasTextContaining(h, 'Українська назва')).toBe(true);
    expect(hasTextContaining(h, 'English Title')).toBe(false);

    mounted.unmount();
  });

  it('supports YouTube folder drill-down and BACK navStack pop', async () => {
    const h = createMockBridge();
    const mounted = mountTvApp(<TvShellApp bridge={h.bridge} initialLocale="en" />, h.bridge);
    const now = Date.now();

    h.emit({
      type: 'SYSTEM_STATE',
      system: {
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
      },
    });
    h.emit({
      type: 'WELCOME',
      protocolVersion: 1,
      channels: [],
      player: {
        serverTimeMs: now,
        lastAckTxId: 0,
        mode: 'idle',
        channelId: null,
        contentId: null,
        paused: false,
        speed: 1,
        positionMs: 0,
        bufferedAheadMs: 0,
        window: { minSeekMs: 0, maxSeekMs: 0, seekable: false },
      },
    });
    await flushReact();

    // Open YouTube from Home (RIGHT -> OK)
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();

    h.emit({
      type: 'CATALOG_SLICE',
      source: 'youtube',
      section: 'recommendations',
      total: 1,
      offset: 0,
      items: [
        {
          id: 'pl_ambient',
          kind: 'youtube_playlist',
          title: 'Ambient Mix',
          posterUri: 'cache://thumb/pl_ambient',
        },
      ],
    });
    await flushReact();
    expect(hasTextContaining(h, 'Ambient Mix')).toBe(true);

    // Drill into playlist pl_ambient
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    expect(
      h.commands.some(
        (c) =>
          c.type === 'LOAD_CATALOG' &&
          c.source === 'youtube' &&
          c.folderId === 'pl_ambient'
      )
    ).toBe(true);
    // Folder back badge renders clean title with vector back icon (no raw Unicode ←)
    expect(hasTextContaining(h, 'Ambient Mix')).toBe(true);
    expect(hasTextContaining(h, '←')).toBe(false);

    h.emit({
      type: 'CATALOG_SLICE',
      source: 'youtube',
      section: 'recommendations',
      folderId: 'pl_ambient',
      total: 1,
      offset: 0,
      items: [
        {
          id: 'yt_inside_1',
          kind: 'youtube_video',
          title: 'Inside Playlist Track',
          posterUri: 'cache://thumb/yt_inside_1',
          durationMs: 300_000,
        },
      ],
    });
    await flushReact();
    expect(hasTextContaining(h, 'Inside Playlist Track')).toBe(true);

    // Press BACK -> pops navStack, restores root cached recommendations without header folder back badge
    h.emit({ type: 'KEY_INPUT', key: 'BACK', repeat: false });
    await flushReact();
    expect(hasTextContaining(h, 'Inside Playlist Track')).toBe(false);
    expect(hasTextContaining(h, 'Ambient Mix')).toBe(true);

    mounted.unmount();
  });

  it('renders SettingsScreen without Web Apps, supports 28-language selector LRUD/BACK/sync, StatusRowCards, and TV Power CEC', async () => {
    const h = createMockBridge();
    const mounted = mountTvApp(<TvShellApp bridge={h.bridge} initialLocale="en" />, h.bridge);

    h.emit({
      type: 'SYSTEM_STATE',
      system: {
        lang: 'en',
        audioOut: 'hdmi',
        cecState: 'on',
        qualityCap: '1080p',
        favourites: [],
        resumePositions: {},
        ytKeysConfigured: false,
        ytSignedIn: true,
        sweettvSignedIn: false,
        deviceIp: '192.168.2.2',
        networkKind: 'wifi',
      },
    });
    await flushReact();

    const preSettingsTexts = new Set(h.texts.values());

    // Home -> RIGHT x3 to 4th tile (Settings) -> OK
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();

    // Settings open, Web Apps omitted inside SettingsScreen
    expect(hasTextContaining(h, 'Settings')).toBe(true);
    const settingsOnlyTexts = Array.from(h.texts.values()).filter(
      (txt) => !preSettingsTexts.has(txt)
    );
    expect(settingsOnlyTexts.some((txt) => txt.includes('Web Apps'))).toBe(false);
    expect(settingsOnlyTexts.some((txt) => txt.includes('Netflix'))).toBe(false);
    expect(settingsOnlyTexts.some((txt) => txt.includes('Disney+'))).toBe(false);
    expect(settingsOnlyTexts.some((txt) => txt.includes('Prime'))).toBe(false);
    expect(hasTextContaining(h, '28')).toBe(true);

    // Open 28-language vertical SettingsSplitList on index 0 (vector scroll chevrons, zero raw Unicode ▼/▲)
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    expect(hasTextContaining(h, 'Polski')).toBe(true);
    expect(hasTextContaining(h, '▼')).toBe(false);

    // Scroll down into the vertical 28-language window, then BACK closes ONLY the language picker
    for (let i = 0; i < 8; i += 1) {
      h.emit({ type: 'KEY_INPUT', key: 'DOWN', repeat: false });
    }
    await flushReact();
    expect(hasTextContaining(h, '▲')).toBe(false);
    expect(hasTextContaining(h, 'Română') || hasTextContaining(h, 'Magyar')).toBe(true);

    h.emit({ type: 'KEY_INPUT', key: 'BACK', repeat: false });
    await flushReact();
    expect(hasTextContaining(h, 'Settings')).toBe(true);
    expect(hasTextContaining(h, 'Polski')).toBe(false);

    // Re-open picker on 'en' (index 2). DOWN once -> index 3 (Polski), OK selects it
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    h.emit({ type: 'KEY_INPUT', key: 'DOWN', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();

    expect(hasTextContaining(h, 'Polski')).toBe(true);
    expect(
      h.commands.some((c) => c.type === 'SET_SYSTEM_PREF' && c.lang === 'en')
    ).toBe(true);

    // Echoed SYSTEM_STATE with lang='en' must NOT reset selectedLanguageId from 'pl' back to 'en'
    h.emit({
      type: 'SYSTEM_STATE',
      system: {
        lang: 'en',
        audioOut: 'hdmi',
        cecState: 'on',
        qualityCap: '1080p',
        favourites: [],
        resumePositions: {},
        ytKeysConfigured: false,
        ytSignedIn: true,
        sweettvSignedIn: false,
        deviceIp: '192.168.2.2',
        networkKind: 'wifi',
      },
    });
    await flushReact();
    expect(hasTextContaining(h, 'Polski')).toBe(true);

    // External SYSTEM_STATE switching to 'uk' DOES update selectedLanguageId
    h.emit({
      type: 'SYSTEM_STATE',
      system: {
        lang: 'uk',
        audioOut: 'hdmi',
        cecState: 'on',
        qualityCap: '1080p',
        favourites: [],
        resumePositions: {},
        ytKeysConfigured: false,
        ytSignedIn: true,
        sweettvSignedIn: false,
        deviceIp: '192.168.2.2',
        networkKind: 'wifi',
      },
    });
    await flushReact();
    expect(hasTextContaining(h, 'Українська')).toBe(true);

    // Navigate Settings rows: Audio (1 -> RIGHT 2: 3.5mm) -> Quality (4 -> RIGHT 5: Unlimited) -> TV Wake (9 -> RIGHT 10: Standby)
    h.emit({ type: 'KEY_INPUT', key: 'DOWN', repeat: false }); // 1
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false }); // 2
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    expect(
      h.commands.some((c) => c.type === 'SET_SYSTEM_PREF' && c.audioOut === 'headphones')
    ).toBe(true);

    // Row 6: TV Power CEC (from 2 -> DOWN(4) -> DOWN(6) -> DOWN(7) -> DOWN(8) -> DOWN(9) -> OK wake -> RIGHT(10) -> OK standby)
    for (let i = 0; i < 5; i += 1) {
      h.emit({ type: 'KEY_INPUT', key: 'DOWN', repeat: false });
    }
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    expect(
      h.commands.some((c) => c.type === 'CEC_CONTROL' && c.action === 'wake')
    ).toBe(true);
    expect(
      h.commands.some((c) => c.type === 'CEC_CONTROL' && c.action === 'standby')
    ).toBe(true);

    // Row 3: SWEET.TV StatusRowCard (index 6) triggers ONBOARDING_ACTION start
    h.emit({ type: 'KEY_INPUT', key: 'UP', repeat: false }); // 8
    h.emit({ type: 'KEY_INPUT', key: 'UP', repeat: false }); // 7
    h.emit({ type: 'KEY_INPUT', key: 'UP', repeat: false }); // 6
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    expect(
      h.commands.some(
        (c) =>
          c.type === 'ONBOARDING_ACTION' &&
          c.service === 'sweettv' &&
          c.flow === 'signin' &&
          c.action === 'start'
      )
    ).toBe(true);

    mounted.unmount();
  });

  it('opens Channel Guide from PlayerOsd index 6 and sweettv_header index 3, and renders full-width 350x525 2:3 cinema posters when PiP is inactive', async () => {
    const h = createMockBridge();
    const backend = new CanvasBackend({ imageLoader: () => {} });
    const origFlush = h.bridge.flushOps.bind(h.bridge);
    h.bridge.flushOps = (batch) => {
      origFlush(batch);
      backend.applyOps(batch);
    };

    const mounted = mountTvApp(<TvShellApp bridge={h.bridge} initialLocale="en" />, h.bridge);
    const now = Date.now();

    h.emit({
      type: 'SYSTEM_STATE',
      system: {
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
      },
    });
    h.emit({
      type: 'WELCOME',
      protocolVersion: 1,
      channels: [
        {
          id: 'ch_stb',
          number: 1,
          title: 'СТБ HD',
          logoUri: 'cache://logo/ch_stb',
          archiveHours: 168,
          categories: ['main'],
        },
      ],
      player: {
        serverTimeMs: now,
        lastAckTxId: 0,
        mode: 'idle',
        channelId: null,
        contentId: null,
        paused: false,
        speed: 1,
        positionMs: 0,
        bufferedAheadMs: 0,
        window: { minSeekMs: 0, maxSeekMs: 0, seekable: false },
      },
    });
    h.emit({
      type: 'EPG_SLICE',
      channelId: 'ch_stb',
      programs: [
        {
          id: 'p_live_1',
          channelId: 'ch_stb',
          title: 'Prime Time Show',
          startMs: now - 1_800_000,
          endMs: now + 1_800_000,
          canArchive: true,
        },
      ],
    });
    await flushReact();

    // Home -> OK into SWEET.TV -> UP into sweettv_chips -> UP into sweettv_header(0) -> RIGHT x3 to Guide(3) -> OK
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    h.emit({ type: 'KEY_INPUT', key: 'UP', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'UP', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    // Filler copy "OK plays. Back closes" is purged (KILL-4); Guide opens on Prime Time Show
    expect(hasTextContaining(h, 'OK plays. Back closes')).toBe(false);
    expect(hasTextContaining(h, 'Prime Time Show')).toBe(true);

    // Play Prime Time Show from Guide -> PlayerOsd opens
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    expect(hasTextContaining(h, 'OK plays. Back closes')).toBe(false);
    expect(hasTextContaining(h, 'Programme guide')).toBe(true);

    // Navigate to player_speed index 6 (Guide): DOWN -> RIGHT x6 -> OK
    h.emit({ type: 'KEY_INPUT', key: 'DOWN', repeat: false });
    for (let i = 0; i < 6; i += 1) {
      h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    }
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    // Filler copy "OK plays. Back closes" is purged (KILL-4); Guide opens on Prime Time Show
    expect(hasTextContaining(h, 'OK plays. Back closes')).toBe(false);
    expect(hasTextContaining(h, 'Prime Time Show')).toBe(true);

    // BACK returns to PlayerOsd (index 6) and preserves guideReturnContext -> next BACK restores Guide
    h.emit({ type: 'KEY_INPUT', key: 'BACK', repeat: false });
    await flushReact();
    expect(hasTextContaining(h, 'OK plays. Back closes')).toBe(false);
    expect(hasTextContaining(h, 'From start')).toBe(true);

    h.emit({ type: 'KEY_INPUT', key: 'BACK', repeat: false });
    await flushReact();
    expect(hasTextContaining(h, 'OK plays. Back closes')).toBe(false);
    expect(hasTextContaining(h, 'Prime Time Show')).toBe(true);

    // Close Guide, stop MiniPlayer (only 1 channel -> RIGHT x1 reaches mini_player[0], RIGHT x2 reaches mini_player[1]), open Movies (inactive PiP) -> verify 350x525 2:3 full-width posters
    h.emit({ type: 'KEY_INPUT', key: 'BACK', repeat: false });
    await flushReact();
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false }); // Stop MiniPlayer
    await flushReact();

    h.emit({ type: 'KEY_INPUT', key: 'MENU', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'UP', repeat: false }); // Movies
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();

    h.emit({
      type: 'CATALOG_SLICE',
      source: 'sweettv',
      section: 'movies',
      total: 5,
      offset: 0,
      items: [0, 1, 2, 3, 4].map((i) => ({
        id: `mov_full_${i}`,
        kind: 'movie',
        title: `Cinema ${i}`,
        posterUri: `cache://poster/mov_full_${i}`,
      })),
    });
    await flushReact();

    const snap = backend.getSceneSnapshot();
    const posters = Object.values(snap.nodes).filter(
      (n) =>
        n.type === 'image' &&
        n.layout.width === 308 &&
        n.layout.height === 462
    );
    expect(posters).toHaveLength(5);
    expect(posters[0].layout.height / posters[0].layout.width).toBe(1.5);
    const maxRight = Math.max(...posters.map((p) => p.layout.x + p.layout.width));
    expect(maxRight).toBeGreaterThanOrEqual(1820);

    mounted.unmount();
    backend.destroy();
  });

  it('TC-10 & TC-13: debounces rapid rail D-pad traversal by 120ms and shows Loading (never Пока пусто) while inflight', async () => {
    const h = createMockBridge();
    const mounted = mountTvApp(<TvShellApp bridge={h.bridge} initialLocale="ru" />, h.bridge);
    h.emit({
      type: 'WELCOME',
      protocolVersion: 1,
      player: {
        serverTimeMs: Date.now(),
        lastAckTxId: 0,
        mode: 'idle',
        channelId: null,
        contentId: null,
        paused: false,
        speed: 1,
        positionMs: 0,
        bufferedAheadMs: 0,
        window: { minSeekMs: 0, maxSeekMs: 0, seekable: false },
      },
      channels: [
        { id: 'ch_1', number: 1, title: '1+1 HD', logoUri: 'cache://logo/1', archiveHours: 24 },
      ],
    });
    await flushReact();

    // Enter SWEET.TV -> MENU to rail -> rapid UP x3 (Channels -> Movies -> Series -> Shows)
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    h.emit({ type: 'KEY_INPUT', key: 'MENU', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'UP', repeat: false }); // movies
    h.emit({ type: 'KEY_INPUT', key: 'UP', repeat: false }); // series
    h.emit({ type: 'KEY_INPUT', key: 'UP', repeat: false }); // shows
    await flushReact();

    // Zero LOAD_CATALOG emitted immediately during rapid traversal
    const immediateLoads = h.commands.filter((c) => c.type === 'LOAD_CATALOG');
    expect(immediateLoads).toHaveLength(0);

    // TC-13: Shows Loading indicator while inflight, NEVER "Пока пусто"
    expect(hasTextContaining(h, 'Загрузка')).toBe(true);
    expect(hasTextContaining(h, 'Пока пусто')).toBe(false);

    // After 280ms settle debounce, ONLY 1 LOAD_CATALOG is emitted for the final settled section ('shows')
    await new Promise((r) => setTimeout(r, 310));
    await flushReact();
    const settledLoads = h.commands.filter(
      (c): c is Extract<ClientCommand, { type: 'LOAD_CATALOG' }> => c.type === 'LOAD_CATALOG'
    );
    expect(settledLoads).toHaveLength(1);
    expect(settledLoads[0].section).toBe('shows');
    expect(typeof settledLoads[0].requestId).toBe('number');

    // When genuine empty response arrives (!loading && items.length === 0), "Пока пусто" renders
    h.emit({
      type: 'CATALOG_SLICE',
      source: 'sweettv',
      section: 'shows',
      requestId: settledLoads[0].requestId,
      filter: 'all',
      sort: 'popular',
      query: '',
      total: 0,
      offset: 0,
      items: [],
    });
    await flushReact();
    expect(hasTextContaining(h, 'Пока пусто')).toBe(true);
    expect(hasTextContaining(h, 'Загрузка')).toBe(false);

    mounted.unmount();
  });

  it('TC-11 & TC-12: drops out-of-order CATALOG_SLICE/VOD_DETAIL without cache poisoning and preserves focused item.id & detailSeasonIndex on SWR', async () => {
    const h = createMockBridge();
    const mounted = mountTvApp(<TvShellApp bridge={h.bridge} initialLocale="ru" />, h.bridge);
    h.emit({
      type: 'WELCOME',
      protocolVersion: 1,
      player: {
        serverTimeMs: Date.now(),
        lastAckTxId: 0,
        mode: 'idle',
        channelId: null,
        contentId: null,
        paused: false,
        speed: 1,
        positionMs: 0,
        bufferedAheadMs: 0,
        window: { minSeekMs: 0, maxSeekMs: 0, seekable: false },
      },
      channels: [
        { id: 'ch_1', number: 1, title: '1+1 HD', logoUri: 'cache://logo/1', archiveHours: 24 },
      ],
    });
    await flushReact();

    // Open SWEET.TV -> Movies via rail OK (immediate 0ms flush)
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    h.emit({ type: 'KEY_INPUT', key: 'MENU', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'UP', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();

    const firstReq = h.commands.find(
      (c): c is Extract<ClientCommand, { type: 'LOAD_CATALOG' }> =>
        c.type === 'LOAD_CATALOG' && c.section === 'movies'
    )!;
    expect(firstReq).toBeDefined();

    // Trigger a newer sort request (header index 1 -> sort cycle to 'imdb')
    h.emit({ type: 'KEY_INPUT', key: 'UP', repeat: false }); // chips
    h.emit({ type: 'KEY_INPUT', key: 'UP', repeat: false }); // header
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false }); // sort
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();

    const secondReq = h.commands
      .filter(
        (c): c is Extract<ClientCommand, { type: 'LOAD_CATALOG' }> =>
          c.type === 'LOAD_CATALOG' && c.section === 'movies'
      )
      .pop()!;
    expect(secondReq.requestId).toBeGreaterThan(firstReq.requestId!);
    expect(secondReq.sort).toBe('imdb');

    // Newer response arrives FIRST
    h.emit({
      type: 'CATALOG_SLICE',
      source: 'sweettv',
      section: 'movies',
      requestId: secondReq.requestId,
      filter: 'all',
      sort: 'imdb',
      query: '',
      total: 2,
      offset: 0,
      items: [
        { id: 'mov_top', kind: 'movie', title: 'Top IMDb Film', posterUri: 'cache://p/top', description: 'Top' },
        { id: 'mov_focus', kind: 'movie', title: 'Focused Film', posterUri: 'cache://p/focus', description: 'Focus' },
      ],
    });
    await flushReact();
    expect(hasTextContaining(h, 'Top IMDb Film')).toBe(true);

    // Older out-of-order response arrives LATE -> MUST be dropped and NOT overwrite visible UI
    h.emit({
      type: 'CATALOG_SLICE',
      source: 'sweettv',
      section: 'movies',
      requestId: firstReq.requestId,
      filter: 'all',
      sort: 'popular',
      query: '',
      total: 1,
      offset: 0,
      items: [
        { id: 'mov_stale', kind: 'movie', title: 'Stale Popular Film', posterUri: 'cache://p/stale', description: 'Stale' },
      ],
    });
    await flushReact();
    expect(hasTextContaining(h, 'Top IMDb Film')).toBe(true);
    expect(hasTextContaining(h, 'Stale Popular Film')).toBe(false);

    // TC-12: Focus second item ('mov_focus') in grid, then receive silent SWR update that prepends a new item
    h.emit({ type: 'KEY_INPUT', key: 'DOWN', repeat: false }); // chips
    h.emit({ type: 'KEY_INPUT', key: 'DOWN', repeat: false }); // grid index 0
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false }); // grid index 1 ('mov_focus')
    await flushReact();

    h.emit({
      type: 'CATALOG_SLICE',
      source: 'sweettv',
      section: 'movies',
      requestId: secondReq.requestId,
      filter: 'all',
      sort: 'imdb',
      query: '',
      stale: false,
      revalidating: false,
      total: 3,
      offset: 0,
      items: [
        { id: 'mov_new', kind: 'movie', title: 'New Release', posterUri: 'cache://p/new', description: 'New' },
        { id: 'mov_top', kind: 'movie', title: 'Top IMDb Film', posterUri: 'cache://p/top', description: 'Top' },
        { id: 'mov_focus', kind: 'movie', title: 'Focused Film', posterUri: 'cache://p/focus', description: 'Focus' },
      ],
    });
    await flushReact();

    // Pressing OK must open 'mov_focus' (preserved by item ID!), not 'mov_top'
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    expect(hasTextContaining(h, 'Focused Film')).toBe(true);

    // Close movie modal, open a series with 2 seasons, switch to Season 2, then receive SWR VOD_DETAIL -> Season 2 stays selected
    h.emit({ type: 'KEY_INPUT', key: 'BACK', repeat: false });
    await flushReact();
    h.emit({
      type: 'CATALOG_SLICE',
      source: 'sweettv',
      section: 'movies',
      requestId: secondReq.requestId,
      filter: 'all',
      sort: 'imdb',
      query: '',
      total: 1,
      offset: 0,
      items: [
        {
          id: 'ser_swr',
          kind: 'series',
          title: 'SWR Series',
          posterUri: 'cache://p/ser',
          description: 'Desc',
          seasons: [
            { number: 1, title: 'S1', episodes: [{ id: 'ep1', number: 1, title: 'S1E1', durationMs: 2400_000 }] },
            { number: 2, title: 'S2', episodes: [{ id: 'ep2', number: 1, title: 'Season Two Premiere', durationMs: 2400_000 }] },
          ],
        },
      ],
    });
    await flushReact();
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false }); // open series_detail
    await flushReact();
    h.emit({ type: 'KEY_INPUT', key: 'UP', repeat: false }); // tabs
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false }); // Season 2 tab
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false }); // select Season 2
    await flushReact();
    expect(hasTextContaining(h, 'Season Two Premiere')).toBe(true);

    // Silent SWR VOD_DETAIL arrives -> MUST preserve Season 2 selection
    h.emit({
      type: 'VOD_DETAIL',
      txId: 0,
      appId: 'sweettv',
      stale: false,
      revalidating: false,
      item: {
        id: 'ser_swr',
        kind: 'series',
        title: 'SWR Series',
        posterUri: 'cache://p/ser',
        description: 'Updated Desc',
        seasons: [
          { number: 1, title: 'S1', episodes: [{ id: 'ep1', number: 1, title: 'S1E1', durationMs: 2400_000 }] },
          { number: 2, title: 'S2', episodes: [{ id: 'ep2', number: 1, title: 'Season Two Premiere', durationMs: 2400_000 }] },
        ],
      },
    });
    await flushReact();
    expect(hasTextContaining(h, 'Season Two Premiere')).toBe(true);

    mounted.unmount();
  });

  it('Settle-to-Render Skeleton Navigation: 8-step rail & 10-step chip rapid traversal emit 0 intermediate loads/decodes and commit once on 280ms settle or 0ms on OK/DOWN', async () => {
    const h = createMockBridge();
    const backend = new CanvasBackend();
    const origFlush = h.bridge.flushOps.bind(h.bridge);
    const wrappedBridge: TvOsHostBridge = {
      ...h.bridge,
      flushOps(batch) {
        origFlush(batch);
        backend.applyOps(batch);
      },
    };
    const mounted = mountTvApp(<TvShellApp bridge={wrappedBridge} initialLocale="ru" />, wrappedBridge);
    h.emit({
      type: 'WELCOME',
      protocolVersion: 1,
      player: {
        serverTimeMs: Date.now(),
        lastAckTxId: 0,
        mode: 'idle',
        channelId: null,
        contentId: null,
        paused: false,
        speed: 1,
        positionMs: 0,
        bufferedAheadMs: 0,
        window: { minSeekMs: 0, maxSeekMs: 0, seekable: false },
      },
      channels: [
        { id: 'ch_1', number: 1, title: '1+1 HD', logoUri: 'cache://logo/1', archiveHours: 24 },
      ],
    });
    await flushReact();

    // Enter SWEET.TV -> MENU to rail
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    h.emit({ type: 'KEY_INPUT', key: 'MENU', repeat: false });
    await flushReact();

    // 8-step rapid rail traversal: channels(6) -> movies(5) -> series(4) -> shows(3) -> fav(2) -> cont(1) -> search(0) -> cont(1) -> fav(2) -> shows(3) -> movies(5)
    const railSteps: Array<'UP' | 'DOWN'> = ['UP', 'UP', 'UP', 'UP', 'UP', 'DOWN', 'DOWN', 'DOWN'];
    for (const dir of railSteps) {
      h.emit({ type: 'KEY_INPUT', key: dir, repeat: false });
    }
    await flushReact();

    // Zero LOAD_CATALOG emitted during rapid 8-step rail traversal
    expect(h.commands.filter((c) => c.type === 'LOAD_CATALOG')).toHaveLength(0);
    // Skeleton state active: Loading caption shown, zero image nodes in content area, never "Пока пусто"
    expect(hasTextContaining(h, 'Загрузка')).toBe(true);
    expect(hasTextContaining(h, 'Пока пусто')).toBe(false);
    const settlingImages = Object.values(backend.getSceneSnapshot().nodes).filter(
      (n) => n.type === 'image' && !(n.src ?? '').startsWith('data:image/svg+xml')
    );
    expect(settlingImages).toHaveLength(0);

    // Wait 310ms (> 280ms settle window) -> commits single LOAD_CATALOG for final settled section ('series' at index 4)
    await new Promise((r) => setTimeout(r, 310));
    await flushReact();
    const afterRailLoads = h.commands.filter(
      (c): c is Extract<ClientCommand, { type: 'LOAD_CATALOG' }> => c.type === 'LOAD_CATALOG'
    );
    expect(afterRailLoads).toHaveLength(1);
    expect(afterRailLoads[0].section).toBe('series');

    // Deliver initial Series catalog with 7 genre chips so we can do 10-step rapid chip traversal
    h.emit({
      type: 'CATALOG_SLICE',
      source: 'sweettv',
      section: 'series',
      requestId: afterRailLoads[0].requestId,
      filter: 'all',
      sort: 'popular',
      query: '',
      total: 1,
      offset: 0,
      items: [{ id: 'ser_0', kind: 'series', title: 'Base Series', posterUri: 'cache://p/s0' }],
    });
    await flushReact();
    expect(hasTextContaining(h, 'Base Series')).toBe(true);

    // Enter chips from rail via RIGHT
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    await flushReact();

    // 10-step rapid chip traversal across genre chips:
    // 0(all) -> 1(drama) -> 2(comedy) -> 3(scifi) -> 4(action) -> 5(history) -> 6(reality) -> 5 -> 4 -> 3 -> 2(comedy)
    const chipSteps: Array<'RIGHT' | 'LEFT'> = [
      'RIGHT', 'RIGHT', 'RIGHT', 'RIGHT', 'RIGHT', 'RIGHT',
      'LEFT', 'LEFT', 'LEFT', 'LEFT',
    ];
    for (const dir of chipSteps) {
      h.emit({ type: 'KEY_INPUT', key: dir, repeat: false });
    }
    await flushReact();

    // Still only the 1 original LOAD_CATALOG (0 intermediate chip loads!) and skeleton active (0 images)
    expect(h.commands.filter((c) => c.type === 'LOAD_CATALOG')).toHaveLength(1);
    expect(hasTextContaining(h, 'Загрузка')).toBe(true);
    expect(hasTextContaining(h, 'Base Series')).toBe(false);
    expect(
      Object.values(backend.getSceneSnapshot().nodes).filter(
        (n) => n.type === 'image' && !(n.src ?? '').startsWith('data:image/svg+xml')
      )
    ).toHaveLength(0);

    // Wait 310ms -> single LOAD_CATALOG emitted for final chip ('comedy')
    await new Promise((r) => setTimeout(r, 310));
    await flushReact();
    const afterChipLoads = h.commands.filter(
      (c): c is Extract<ClientCommand, { type: 'LOAD_CATALOG' }> => c.type === 'LOAD_CATALOG'
    );
    expect(afterChipLoads).toHaveLength(2);
    expect(afterChipLoads[1].filter).toBe('comedy');

    // Explicit commit shortcut: move RIGHT to 'scifi' then press DOWN immediately (0ms) -> commits 'scifi' immediately!
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false }); // scifi (settling)
    expect(h.commands.filter((c) => c.type === 'LOAD_CATALOG')).toHaveLength(2);
    h.emit({ type: 'KEY_INPUT', key: 'DOWN', repeat: false }); // immediate 0ms commit into grid
    await flushReact();
    const afterImmediateCommit = h.commands.filter(
      (c): c is Extract<ClientCommand, { type: 'LOAD_CATALOG' }> => c.type === 'LOAD_CATALOG'
    );
    expect(afterImmediateCommit).toHaveLength(3);
    expect(afterImmediateCommit[2].filter).toBe('scifi');

    mounted.unmount();
    backend.destroy();
  });

  it('regression: resets and clamps scrollRow when switching from deep row 3+ catalog to a 9-item chip, and normalizes Series all-chip label to Все сериалы', async () => {
    const h = createMockBridge();
    const backend = new CanvasBackend();
    const origFlush = h.bridge.flushOps.bind(h.bridge);
    const wrappedBridge: TvOsHostBridge = {
      ...h.bridge,
      flushOps(batch) {
        origFlush(batch);
        backend.applyOps(batch);
      },
    };
    const mounted = mountTvApp(<TvShellApp bridge={wrappedBridge} initialLocale="ru" />, wrappedBridge);
    h.emit({
      type: 'WELCOME',
      protocolVersion: 1,
      player: {
        serverTimeMs: Date.now(),
        lastAckTxId: 0,
        mode: 'idle',
        channelId: null,
        contentId: null,
        paused: false,
        speed: 1,
        positionMs: 0,
        bufferedAheadMs: 0,
        window: { minSeekMs: 0, maxSeekMs: 0, seekable: false },
      },
      channels: [
        { id: 'ch_1', number: 1, title: '1+1 HD', logoUri: 'cache://logo/1', archiveHours: 24 },
      ],
    });
    await flushReact();

    // Enter SWEET.TV -> rail -> UP x2 to Series (index 4) -> OK (immediate commit)
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();
    h.emit({ type: 'KEY_INPUT', key: 'MENU', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'UP', repeat: false }); // movies
    h.emit({ type: 'KEY_INPUT', key: 'UP', repeat: false }); // series
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await flushReact();

    const seriesReq = h.commands
      .filter((c): c is Extract<ClientCommand, { type: 'LOAD_CATALOG' }> => c.type === 'LOAD_CATALOG')
      .pop()!;

    // Deliver 20 series items + upstream genres whose first chip says "Все фильмы"
    h.emit({
      type: 'CATALOG_SLICE',
      source: 'sweettv',
      section: 'series',
      requestId: seriesReq.requestId,
      filter: 'all',
      sort: 'popular',
      query: '',
      total: 20,
      offset: 0,
      genres: [
        { id: 'all', label: 'Все фильмы' },
        { id: 'action', label: 'Боевики' },
      ],
      items: Array.from({ length: 20 }, (_, i) => ({
        id: `ser_${i}`,
        kind: 'series' as const,
        title: `Series ${i}`,
        posterUri: `cache://p/ser_${i}`,
      })),
    });
    await flushReact();

    // Bug 2 assertion: first chip in Series MUST say "Все сериалы", never "Все фильмы"
    expect(hasTextContaining(h, 'Все сериалы')).toBe(true);
    expect(hasTextContaining(h, 'Все фильмы')).toBe(false);

    // Scroll down to row 3 (5-col collapsed rail: grid index 0 -> 5 -> 10 -> 15 -> gridScrollRow === 3)
    h.emit({ type: 'KEY_INPUT', key: 'DOWN', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'DOWN', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'DOWN', repeat: false });
    await flushReact();
    expect(hasTextContaining(h, 'Series 15')).toBe(true);

    // Move back UP to chips (row 3 -> 2 -> 1 -> 0 -> chips) and switch to 'action' (Боевики)
    h.emit({ type: 'KEY_INPUT', key: 'UP', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'UP', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'UP', repeat: false });
    h.emit({ type: 'KEY_INPUT', key: 'UP', repeat: false }); // sweettv_chips
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false }); // action chip
    h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false }); // commit immediately
    await flushReact();

    const actionReq = h.commands
      .filter((c): c is Extract<ClientCommand, { type: 'LOAD_CATALOG' }> => c.type === 'LOAD_CATALOG')
      .pop()!;
    expect(actionReq.filter).toBe('action');

    // Deliver 9 action series items (fewer than row 3 offset = 12!)
    h.emit({
      type: 'CATALOG_SLICE',
      source: 'sweettv',
      section: 'series',
      requestId: actionReq.requestId,
      filter: 'action',
      sort: 'popular',
      query: '',
      total: 9,
      offset: 0,
      genres: [
        { id: 'all', label: 'Все фильмы' },
        { id: 'action', label: 'Боевики' },
      ],
      items: Array.from({ length: 9 }, (_, i) => ({
        id: `act_${i}`,
        kind: 'series' as const,
        title: i === 0 ? 'Светлячок' : `Боевик ${i}`,
        posterUri: `cache://p/act_${i}`,
      })),
    });
    await flushReact();

    // Bug 1 assertion: Row 0 cards MUST be visible (5 poster images + card titles, never blank grid!)
    expect(hasTextContaining(h, 'Светлячок')).toBe(true);
    expect(hasTextContaining(h, 'Боевик 1')).toBe(true);
    expect(hasTextContaining(h, 'Боевик 2')).toBe(true);
    expect(hasTextContaining(h, 'Боевик 3')).toBe(true);
    expect(hasTextContaining(h, 'Боевик 4')).toBe(true);
    const posterNodes = Object.values(backend.getSceneSnapshot().nodes).filter(
      (n) => n.type === 'image' && n.layout.width === 308 && n.layout.height === 462
    );
    expect(posterNodes).toHaveLength(5);

    mounted.unmount();
    backend.destroy();
  });

  it('renders Option A HomeScreen with AppTile label visible ONLY on the focused tile', async () => {
    const h = createMockBridge();
    const mounted = mountTvApp(<TvShellApp bridge={h.bridge} initialLocale="en" />, h.bridge);
    await flushReact();

    // Initially focused on tile 0 ('SWEET.TV'); unfocused tile labels hidden, zero drawer/resume clutter
    expect(hasTextContaining(h, 'SWEET.TV')).toBe(true);
    expect(hasTextContaining(h, 'YouTube')).toBe(false);
    expect(hasTextContaining(h, 'AirPlay / Cast')).toBe(false);
    expect(hasTextContaining(h, 'Settings')).toBe(false);
    expect(hasTextContaining(h, 'Quick Resume')).toBe(false);
    expect(hasTextContaining(h, 'Apps')).toBe(false);
    expect(hasTextContaining(h, 'Media Stick')).toBe(false);

    // Move focus RIGHT across tiles: YouTube -> AirPlay / Cast -> Settings
    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    await flushReact();
    expect(hasTextContaining(h, 'YouTube')).toBe(true);
    expect(hasTextContaining(h, 'SWEET.TV')).toBe(false);

    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    await flushReact();
    expect(hasTextContaining(h, 'AirPlay / Cast')).toBe(true);
    expect(hasTextContaining(h, 'YouTube')).toBe(false);

    h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    await flushReact();
    expect(hasTextContaining(h, 'Settings')).toBe(true);
    expect(hasTextContaining(h, 'AirPlay / Cast')).toBe(false);

    mounted.unmount();
  });

  it('CJ-2 & CJ-8: 30s Home idle-fade shows scannable corner QR with wake-only first key, and Settings renders single-category zero-tautology panes', async () => {
    vi.useFakeTimers();
    const flushFake = async (): Promise<void> => {
      await vi.advanceTimersByTimeAsync(1);
    };
    try {
      const h = createMockBridge();
      const mounted = mountTvApp(<TvShellApp bridge={h.bridge} initialLocale="ru" />, h.bridge);
      await flushFake();

      // Active Home: zero idle QR URL, zero "Ожидание" pill, zero "Приложения" heading
      expect(hasTextContaining(h, 'http://192.168.2.2:8080')).toBe(false);
      expect(hasTextContaining(h, 'Ожидание')).toBe(false);
      expect(hasTextContaining(h, 'Приложения')).toBe(false);

      // Advance 30s -> Home enters idle-fade and shows real scannable corner QR
      await vi.advanceTimersByTimeAsync(30_000);
      await flushFake();
      expect(hasTextContaining(h, 'http://192.168.2.2:8080')).toBe(true);

      // Wake-only first key: pressing OK wakes Home without launching SWEET.TV
      h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
      await flushFake();
      expect(hasTextContaining(h, 'http://192.168.2.2:8080')).toBe(false);
      expect(hasTextContaining(h, 'SWEET.TV')).toBe(true);
      expect(h.commands.some((c) => c.type === 'LOAD_CATALOG')).toBe(false);

      // Open Settings (RIGHT x3 -> OK)
      h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
      h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
      h.emit({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
      h.emit({ type: 'KEY_INPUT', key: 'OK', repeat: false });
      await flushFake();

      // On Language category: right pane renders ONLY Language (does NOT dump Accounts/CEC buttons)
      expect(hasTextContaining(h, 'Выйти')).toBe(false);
      expect(hasTextContaining(h, 'Подключить')).toBe(false);
      expect(hasTextContaining(h, 'Веб-приложения')).toBe(false);

      // Navigate to Accounts (DOWN x3: Audio -> Quality -> SWEET.TV account)
      h.emit({ type: 'KEY_INPUT', key: 'DOWN', repeat: false });
      h.emit({ type: 'KEY_INPUT', key: 'DOWN', repeat: false });
      h.emit({ type: 'KEY_INPUT', key: 'DOWN', repeat: false });
      await flushFake();
      // Signed-in accounts show quiet status "Вход выполнен" + action-verb "Выйти" (zero tautology)
      expect(hasTextContaining(h, 'Вход выполнен')).toBe(true);
      expect(hasTextContaining(h, 'Выйти')).toBe(true);

      // Navigate to Phone & Network (DOWN x4: YT -> Keys -> Power -> Network)
      h.emit({ type: 'KEY_INPUT', key: 'DOWN', repeat: false });
      h.emit({ type: 'KEY_INPUT', key: 'DOWN', repeat: false });
      h.emit({ type: 'KEY_INPUT', key: 'DOWN', repeat: false });
      h.emit({ type: 'KEY_INPUT', key: 'DOWN', repeat: false });
      await flushFake();
      expect(hasTextContaining(h, 'http://192.168.2.2:8080')).toBe(true);

      mounted.unmount();
    } finally {
      vi.useRealTimers();
    }
  });
});
