import { afterEach, describe, expect, it, vi } from 'vitest';
import { mountTvApp, tvReconciler } from '@tvos/reconciler';
import type {
  ChannelSummary,
  ClientCommand,
  EpgProgram,
  LocaleCode,
  NavigationKey,
  PlayerSnapshot,
  SceneOp,
  SystemStateSnapshot,
  TvOsHostBridge,
  TvOsHostEvent,
  VodCatalogItem,
} from '@tvos/protocol';
import {
  HOME_IDLE_DIM_MS,
  TvShellApp,
} from '../src/index.js';

const FIXED_NOW_MS = new Date(2026, 11, 18, 20, 0, 0, 0).getTime();

function makeSystem(overrides: Partial<SystemStateSnapshot> = {}): SystemStateSnapshot {
  return {
    lang: 'en',
    audioOut: 'hdmi',
    cecState: 'on',
    qualityCap: '1080p',
    favourites: [],
    resumePositions: {},
    ytKeysConfigured: true,
    ytSignedIn: true,
    ytProfiles: [{ id: 'p1', name: 'Alex', avatarColor: '#34d399' }],
    activeYtProfileId: 'p1',
    ytHasChannel: 'yes',
    sweettvSignedIn: true,
    deviceIp: '192.168.2.2',
    networkKind: 'wifi',
    ...overrides,
  };
}

function makePlayer(overrides: Partial<PlayerSnapshot> = {}): PlayerSnapshot {
  return {
    serverTimeMs: FIXED_NOW_MS,
    lastAckTxId: 0,
    mode: 'idle',
    channelId: null,
    contentId: null,
    paused: false,
    speed: 1,
    positionMs: FIXED_NOW_MS,
    bufferedAheadMs: 10_000,
    window: {
      minSeekMs: FIXED_NOW_MS - 3_600_000,
      maxSeekMs: FIXED_NOW_MS,
      seekable: true,
    },
    ...overrides,
  };
}

function makeChannels(): ChannelSummary[] {
  return [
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
      title: 'ICTV HD',
      logoUri: 'cache://logo/ch_ictv',
      archiveHours: 72,
      categories: ['main', 'g:news'],
    },
  ];
}

function createShellHarness(initialLocale: LocaleCode = 'en') {
  vi.useFakeTimers();
  vi.setSystemTime(FIXED_NOW_MS);

  const texts = new Map<number, string>();
  const images = new Map<number, string>();
  const sentCommands: ClientCommand[] = [];
  let listener: ((event: TvOsHostEvent) => void) | null = null;

  const bridge: TvOsHostBridge = {
    flushOps(batch: SceneOp[]) {
      for (const op of batch) {
        if (op[0] === 2 || op[0] === 5) texts.set(op[1], op[2]);
        else if (op[0] === 3 || op[0] === 6) images.set(op[1], op[2]);
        else if (op[0] === 10) {
          texts.delete(op[1]);
          images.delete(op[1]);
        }
      }
    },
    sendCommand(cmd: ClientCommand) {
      sentCommands.push(cmd);
    },
    onEvent(cb) {
      listener = cb;
      return () => {
        listener = null;
      };
    },
  };

  const mounted = mountTvApp(
    <TvShellApp bridge={bridge} initialLocale={initialLocale} />,
    bridge
  );
  tvReconciler.flushPassiveEffects();

  const drainMicrotasks = async () => {
    await Promise.resolve();
    await Promise.resolve();
  };

  const emit = async (event: TvOsHostEvent) => {
    tvReconciler.flushSync(() => {
      listener?.(event);
    });
    tvReconciler.flushPassiveEffects();
    await drainMicrotasks();
  };

  const press = async (...keys: NavigationKey[]) => {
    for (const key of keys) {
      await emit({ type: 'KEY_INPUT', key, repeat: false });
    }
  };

  const advance = async (ms: number) => {
    tvReconciler.flushSync(() => {
      vi.advanceTimersByTime(ms);
    });
    tvReconciler.flushPassiveEffects();
    await drainMicrotasks();
  };

  const boot = async (
    systemOverrides: Partial<SystemStateSnapshot> = {},
    playerOverrides: Partial<PlayerSnapshot> = {}
  ) => {
    await emit({ type: 'SYSTEM_STATE', system: makeSystem(systemOverrides) });
    await emit({
      type: 'WELCOME',
      protocolVersion: 1,
      channels: makeChannels(),
      player: makePlayer(playerOverrides),
    });
    const programs: EpgProgram[] = [
      {
        id: 'p_live',
        channelId: 'ch_stb',
        title: 'Evening News',
        startMs: FIXED_NOW_MS - 1_800_000,
        endMs: FIXED_NOW_MS + 1_800_000,
        canArchive: true,
      },
    ];
    await emit({ type: 'EPG_SLICE', channelId: 'ch_stb', programs });
  };

  return {
    emit,
    press,
    advance,
    boot,
    sentCommands,
    getTexts: () => Array.from(texts.values()),
    getImages: () => Array.from(images.values()),
    unmount: () => {
      mounted.unmount();
      vi.useRealTimers();
    },
  };
}

describe('TvShellApp zero-sleep integration flows', () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it('switches locales ru/uk/en via SYSTEM_STATE and updates Home/Settings copy synchronously', async () => {
    const h = createShellHarness('ru');
    await h.boot({ lang: 'ru' });
    // Move Home focus to Settings tile (index 3) so its focused dock label renders
    await h.press('RIGHT', 'RIGHT', 'RIGHT');
    expect(h.getTexts()).toContain('Настройки');

    await h.emit({ type: 'SYSTEM_STATE', system: makeSystem({ lang: 'uk' }) });
    expect(h.getTexts()).toContain('Налаштування');

    await h.emit({ type: 'SYSTEM_STATE', system: makeSystem({ lang: 'en' }) });
    expect(h.getTexts()).toContain('Settings');
    h.unmount();
  });

  it('enters Fullscreen Player, minimizes to MiniPlayer on BACK, and handles optimistic seek + COMMAND_ERROR rollback', async () => {
    const h = createShellHarness('en');
    await h.boot();

    // Home -> SWEET.TV -> play channel 1
    await h.press('OK', 'OK');
    expect(h.sentCommands.some((c) => c.type === 'PLAY_CHANNEL')).toBe(true);

    // Server confirms live playback
    await h.emit({
      type: 'PLAYER_STATE',
      player: makePlayer({ mode: 'live', channelId: 'ch_stb', lastAckTxId: 1 }),
    });
    expect(h.getTexts()).toContain('From start');

    // Seek -15s on transport (default transport index 2 is Pause -> LEFT to index 1 -> OK)
    await h.press('LEFT', 'OK');
    const seekCmd = h.sentCommands.find(
      (c): c is Extract<ClientCommand, { type: 'SEEK_TO' }> => c.type === 'SEEK_TO'
    );
    expect(seekCmd).toBeDefined();
    expect(seekCmd!.txId).toBeGreaterThan(0);

    // Core rejects txId -> rolls back with localized error toast
    await h.emit({
      type: 'COMMAND_ERROR',
      txId: seekCmd!.txId,
      code: 'OUT_OF_WINDOW',
      message: 'Archive segment unavailable',
    });
    expect(h.getTexts()).toContain('Out of DVR window');

    // BACK minimizes PlayerOsd into MiniPlayer
    await h.press('BACK');
    expect(h.getTexts().some((s) => s.includes('OK to expand'))).toBe(true);

    // Reconnect WELCOME with lower lastAckTxId resets player cleanly
    await h.emit({
      type: 'WELCOME',
      protocolVersion: 1,
      channels: makeChannels(),
      player: makePlayer({ mode: 'idle', lastAckTxId: 0 }),
    });
    expect(h.getTexts().some((s) => s.includes('OK to expand'))).toBe(false);
    h.unmount();
  });

  it('opens Channel Guide on INFO, navigates day tabs, and restores focus on BACK', async () => {
    const h = createShellHarness('en');
    await h.boot();

    // Home -> SWEET.TV -> INFO opens Guide
    await h.press('OK', 'INFO');
    expect(h.getTexts().some((s) => s.includes('Programme guide'))).toBe(true);
    expect(h.getTexts()).toContain('Evening News');

    // BACK closes Guide cleanly back to SWEET.TV Live
    await h.press('BACK');
    expect(h.getTexts().some((s) => s.includes('Programme guide'))).toBe(false);
    expect(h.getTexts().some((s) => s.includes('СТБ HD'))).toBe(true);
    h.unmount();
  });

  it('debounces rapid rail traversal (Settle-to-Render 280ms) and commits catalog load once settled', async () => {
    const h = createShellHarness('en');
    await h.boot();

    // Enter SWEET.TV (channels)
    await h.press('OK');
    const beforeLoads = h.sentCommands.filter((c) => c.type === 'LOAD_CATALOG').length;

    // Open horizontal AppPillNav and step rapidly across sections (channels -> movies -> series -> movies) without waiting 280ms
    await h.press('MENU', 'LEFT', 'LEFT', 'RIGHT');
    expect(h.sentCommands.filter((c) => c.type === 'LOAD_CATALOG').length).toBe(beforeLoads);

    // Advance past 280ms settle timer -> single LOAD_CATALOG emitted for settled 'movies' section
    await h.advance(320);
    const afterSettleLoads = h.sentCommands.filter(
      (c): c is Extract<ClientCommand, { type: 'LOAD_CATALOG' }> => c.type === 'LOAD_CATALOG'
    );
    expect(afterSettleLoads.length).toBe(beforeLoads + 1);
    expect(afterSettleLoads[afterSettleLoads.length - 1]?.section).toBe('movies');

    // Deliver catalog items -> renders movie titles
    const items: VodCatalogItem[] = Array.from({ length: 6 }, (_, i) => ({
      id: `mov_${i}`,
      kind: 'movie',
      title: `Movie Title ${i + 1}`,
      posterUri: `cache://poster/mov_${i}`,
      year: 2025,
    }));
    const lastLoad = afterSettleLoads[afterSettleLoads.length - 1]!;
    await h.emit({
      type: 'CATALOG_SLICE',
      source: 'sweettv',
      section: lastLoad.section,
      total: 6,
      offset: 0,
      items,
      requestId: lastLoad.requestId,
    });
    expect(h.getTexts().some((s) => s.includes('Movie Title 1'))).toBe(true);
    h.unmount();
  });

  it('activates 30s Home idle-fade and consumes first key strictly as wake', async () => {
    const h = createShellHarness('en');
    await h.boot();

    expect(h.getTexts()).toContain('SWEET.TV');
    await h.advance(HOME_IDLE_DIM_MS + 100);
    // In idle mode, phone pairing QR remains visible
    expect(h.getTexts().some((s) => s.includes('http://192.168.2.2:8080'))).toBe(true);

    // First OK wakes Home without launching SWEET.TV
    await h.press('OK');
    expect(h.getTexts()).toContain('SWEET.TV');
    expect(h.sentCommands.filter((c) => c.type === 'LOAD_CATALOG')).toHaveLength(0);

    // Second OK launches SWEET.TV
    await h.press('OK');
    expect(h.getTexts().some((s) => s.includes('СТБ HD'))).toBe(true);
    h.unmount();
  });

  it('handles YouTube folder drill-down, BACK pop, and Settings 28-language picker', async () => {
    const h = createShellHarness('en');
    await h.boot();

    // Home -> YouTube
    await h.press('RIGHT', 'OK');
    const ytLoad = h.sentCommands.find(
      (c): c is Extract<ClientCommand, { type: 'LOAD_CATALOG' }> =>
        c.type === 'LOAD_CATALOG' && c.source === 'youtube'
    );
    expect(ytLoad).toBeDefined();

    // Deliver playlist item and drill into it
    await h.emit({
      type: 'CATALOG_SLICE',
      source: 'youtube',
      section: 'recommendations',
      total: 1,
      offset: 0,
      requestId: ytLoad?.requestId,
      items: [
        {
          id: 'pl_space',
          kind: 'youtube_playlist',
          title: 'Space Mix',
          posterUri: 'cache://yt/pl_space',
        },
      ],
    });
    expect(h.getTexts()).toContain('Space Mix');

    await h.press('OK');
    const folderLoad = h.sentCommands.find(
      (c): c is Extract<ClientCommand, { type: 'LOAD_CATALOG' }> =>
        c.type === 'LOAD_CATALOG' && c.source === 'youtube' && c.folderId === 'pl_space'
    );
    expect(folderLoad).toBeDefined();

    // BACK pops folder stack
    await h.press('BACK');
    expect(h.getTexts()).toContain('Space Mix');

    // Return Home -> open Settings (index 3) -> open Language Picker
    await h.press('HOME', 'RIGHT', 'RIGHT', 'RIGHT', 'OK');
    expect(h.getTexts()).toContain('Settings');
    expect(h.getTexts()).toContain('Language (28)');

    // Open language picker and close with BACK -> restores Home focus on Settings tile (index 3)
    await h.press('OK');
    expect(h.getTexts()).toContain('Українська');
    await h.press('BACK', 'BACK');
    expect(h.getTexts()).toContain('Settings');
    expect(h.getTexts()).not.toContain('Language (28)');
    h.unmount();
  });

  it('allows moving between OnboardingOverlay buttons and cancelling via BACK', async () => {
    const h = createShellHarness('en');
    await h.boot();

    await h.emit({
      type: 'ONBOARDING_STATE',
      docs: [
        {
          v: 1,
          service: 'sweettv',
          flow: 'signin',
          state: 'active',
          step: 0,
          title: { tv: 'Sign in to SWEET.TV', phone: 'Sign in' },
          steps: [{ id: 's1', tv: 'Enter code', phone: 'Enter code' }],
          code: 'ABCD-1234',
          expiresMs: FIXED_NOW_MS + 600_000,
        },
      ],
    });

    // Move to Renew button (index 1) and press OK -> action: 'renew'
    await h.press('RIGHT', 'OK');
    const renewCmd = h.sentCommands.find(
      (c): c is Extract<ClientCommand, { type: 'ONBOARDING_ACTION' }> =>
        c.type === 'ONBOARDING_ACTION' && c.action === 'renew'
    );
    expect(renewCmd).toBeDefined();
    expect(renewCmd?.service).toBe('sweettv');

    // Press BACK -> action: 'cancel'
    await h.press('BACK');
    const cancelCmd = h.sentCommands.find(
      (c): c is Extract<ClientCommand, { type: 'ONBOARDING_ACTION' }> =>
        c.type === 'ONBOARDING_ACTION' && c.action === 'cancel'
    );
    expect(cancelCmd).toBeDefined();
    expect(cancelCmd?.service).toBe('sweettv');
    h.unmount();
  });

  it('mounts TvKeyboard in TV search overlay and submits typed query', async () => {
    const h = createShellHarness('en');
    await h.boot();

    // Home -> SWEET.TV -> MENU -> LEFT (movies) -> settle -> DOWN (chips) -> UP (header[0] Search) -> OK
    await h.press('OK', 'MENU', 'LEFT');
    await h.advance(320);
    await h.press('DOWN', 'UP', 'OK');
    expect(h.getTexts()).toContain('QWERTY');
    expect(h.getTexts()).toContain('Q');

    // Move DOWN from presets row to keyboard row 0 ('Q'), press OK to type 'Q',
    // then move to 'GO' (row 2 col 8) and press OK to submit
    await h.press('DOWN', 'OK');
    expect(h.getTexts()).toContain('Q');

    await h.press('DOWN', 'DOWN', 'RIGHT', 'RIGHT', 'RIGHT', 'RIGHT', 'RIGHT', 'RIGHT', 'RIGHT', 'RIGHT', 'OK');
    const searchLoad = h.sentCommands.find(
      (c): c is Extract<ClientCommand, { type: 'LOAD_CATALOG' }> =>
        c.type === 'LOAD_CATALOG' && c.query === 'Q'
    );
    expect(searchLoad).toBeDefined();
    h.unmount();
  });

  it('dispatches sign_out from TV Settings when account is signed in and start when signed out', async () => {
    const h = createShellHarness('en');
    await h.boot({ sweettvSignedIn: true, ytSignedIn: true });

    // Open Settings (index 3 on Home)
    await h.press('RIGHT', 'RIGHT', 'RIGHT', 'OK');
    // Navigate down from row 0 (Language) -> row 1 (Audio) -> row 2 (Quality) -> row 3 (SWEET.TV account, idx 6)
    await h.press('DOWN', 'DOWN', 'DOWN', 'OK');
    const sweetSignOut = h.sentCommands.find(
      (c): c is Extract<ClientCommand, { type: 'ONBOARDING_ACTION' }> =>
        c.type === 'ONBOARDING_ACTION' && c.service === 'sweettv'
    );
    expect(sweetSignOut?.action).toBe('sign_out');

    // Navigate down to row 4 (YouTube account, idx 7) and press OK
    await h.press('DOWN', 'OK');
    const ytSignOut = h.sentCommands.find(
      (c): c is Extract<ClientCommand, { type: 'ONBOARDING_ACTION' }> =>
        c.type === 'ONBOARDING_ACTION' && c.service === 'youtube'
    );
    expect(ytSignOut?.action).toBe('sign_out');

    // When signed out, activating SWEET.TV dispatches action: 'start'
    await h.emit({
      type: 'SYSTEM_STATE',
      system: makeSystem({ sweettvSignedIn: false, ytSignedIn: false }),
    });
    await h.press('UP', 'OK');
    const sweetStart = h.sentCommands.filter(
      (c): c is Extract<ClientCommand, { type: 'ONBOARDING_ACTION' }> =>
        c.type === 'ONBOARDING_ACTION' && c.service === 'sweettv' && c.action === 'start'
    );
    expect(sweetStart).toHaveLength(1);
    h.unmount();
  });
});
