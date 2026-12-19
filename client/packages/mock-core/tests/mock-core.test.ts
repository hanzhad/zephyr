import { describe, expect, it, vi } from 'vitest';
import {
  applyCommandError,
  applyPlayerSnapshot,
  containsSecretPattern,
  createOptimisticTimelineStore,
  enqueueOptimisticCommand,
  type ClientCommand,
  type CoreEvent,
  type PreviewFrame,
  type SceneOp,
  type TvOsHostEvent,
} from '@tvos/protocol';
import {
  DEFAULT_DEMO_ANCHOR_MS,
  MockCoreEngine,
  createDemoDataset,
  createDemoOnboardingDoc,
  getCatalogMeta,
} from '../src/index.js';

describe('demo-data', () => {
  it('provides deterministic 12 channels, 7-day EPG, VOD, shows, YouTube, and cache:// URIs', () => {
    const dataset = createDemoDataset(DEFAULT_DEMO_ANCHOR_MS);
    expect(dataset.channels).toHaveLength(12);
    expect(dataset.vodItems).toHaveLength(12);
    expect(dataset.showItems).toHaveLength(6);
    expect(dataset.youtubeItems).toHaveLength(12);

    const archiveHours = new Set(dataset.channels.map((c) => c.archiveHours));
    expect(archiveHours).toEqual(new Set([0, 24, 72, 168]));

    const stb = dataset.channels.find((c) => c.id === 'ch_stb');
    expect(stb?.title).toBe('СТБ HD');

    const stbLive = dataset.epgPrograms.find((p) => p.id === 'epg_ch_stb_live');
    const stbNext = dataset.epgPrograms.find((p) => p.id === 'epg_ch_stb_next');
    expect(stbLive?.title).toBe("Холостяк-15. В'ячеслав Кравцов Episode 7");
    expect(stbNext?.title).toBe('Звернення Президента');

    // Includes expired archive rows (canArchive: false) and playable archive rows
    const expiredArchiveRows = dataset.epgPrograms.filter(
      (p) => p.channelId === 'ch_stb' && p.endMs <= DEFAULT_DEMO_ANCHOR_MS && p.canArchive === false
    );
    expect(expiredArchiveRows.length).toBeGreaterThan(0);

    // Every image URI uses cache:// scheme
    for (const ch of dataset.channels) {
      expect(ch.logoUri).toMatch(/^cache:\/\/logo\//);
    }
    for (const item of [...dataset.vodItems, ...dataset.showItems, ...dataset.youtubeItems]) {
      expect(item.posterUri).toMatch(/^cache:\/\/(poster|thumb)\//);
      if (item.bannerUri) {
        expect(item.bannerUri).toMatch(/^cache:\/\/(poster|thumb)\//);
      }
    }
  });
});

describe('MockCoreEngine', () => {
  it('emits WELCOME, state snapshots, EPG_SLICE, and 5000ms periodic PLAYER_STATE ticks', () => {
    vi.useFakeTimers();
    try {
      let now = DEFAULT_DEMO_ANCHOR_MS;
      const engine = new MockCoreEngine({
        nowMs: () => now,
        latencyMs: 0,
        tickIntervalMs: 5000,
      });

      const events: CoreEvent[] = [];
      engine.onEvent((e) => events.push(e));
      engine.connect();

      expect(events[0]?.type).toBe('WELCOME');
      const welcome = events[0] as Extract<CoreEvent, { type: 'WELCOME' }>;
      expect(welcome.protocolVersion).toBe(1);
      expect(welcome.channels).toHaveLength(12);
      expect(welcome.player.channelId).toBe('ch_stb');
      expect(welcome.player.title).toBe("Холостяк-15. В'ячеслав Кравцов Episode 7");

      expect(events.some((e) => e.type === 'SYSTEM_STATE')).toBe(true);
      expect(events.some((e) => e.type === 'CAST_STATE')).toBe(true);
      expect(events.some((e) => e.type === 'QUICK_RESUME_LIST')).toBe(true);
      expect(events.some((e) => e.type === 'EPG_SLICE')).toBe(true);

      const playerEventsBefore = events.filter((e) => e.type === 'PLAYER_STATE').length;
      now += 2000;
      vi.advanceTimersByTime(2000);
      // No 60 Hz ticks before 5000ms
      expect(events.filter((e) => e.type === 'PLAYER_STATE').length).toBe(playerEventsBefore);

      now += 3000;
      vi.advanceTimersByTime(3000);
      expect(events.filter((e) => e.type === 'PLAYER_STATE').length).toBe(playerEventsBefore + 1);

      engine.disconnect();
    } finally {
      vi.useRealTimers();
    }
  });

  it('handles live -> archive -> live rollover, speed > 1.25 abrCap 720p, and speed/abrCap reset', () => {
    let now = DEFAULT_DEMO_ANCHOR_MS;
    const engine = new MockCoreEngine({
      nowMs: () => now,
      latencyMs: 0,
      autoStartTimers: false,
    });

    const playerEvents: Array<Extract<CoreEvent, { type: 'PLAYER_STATE' }>['player']> = [];
    engine.onEvent((e) => {
      if (e.type === 'PLAYER_STATE') {
        playerEvents.push(e.player);
      }
    });
    engine.connect();

    // Seek backward 10 seconds -> archive
    engine.sendCommand({
      type: 'SEEK_TO',
      txId: 1,
      targetMs: now - 10_000,
    });
    const afterSeek = playerEvents.at(-1)!;
    expect(afterSeek.lastAckTxId).toBe(1);
    expect(afterSeek.mode).toBe('archive');
    expect(afterSeek.positionMs).toBe(now - 10_000);

    // Speed 2x -> abrCap drops to 720p
    engine.sendCommand({
      type: 'SET_SPEED',
      txId: 2,
      speed: 2,
    });
    const afterSpeed = playerEvents.at(-1)!;
    expect(afterSpeed.lastAckTxId).toBe(2);
    expect(afterSpeed.speed).toBe(2);
    expect(afterSpeed.abrCap).toBe('720p');

    // Advance wall clock by 12s at 2x speed -> catches up to live edge -> live + speed 1 + abrCap 1080p
    now += 12_000;
    const synced = engine.sync();
    expect(synced.mode).toBe('live');
    expect(synced.speed).toBe(1);
    expect(synced.abrCap).toBe('1080p');
    expect(synced.positionMs).toBe(now);
    expect(playerEvents.at(-1)?.mode).toBe('live');
    expect(playerEvents.at(-1)?.speed).toBe(1);
  });

  it('rolls programId and title across EPG program endMs boundary', () => {
    let now = DEFAULT_DEMO_ANCHOR_MS;
    const engine = new MockCoreEngine({
      nowMs: () => now,
      latencyMs: 0,
      autoStartTimers: false,
    });

    const playerEvents: Array<Extract<CoreEvent, { type: 'PLAYER_STATE' }>['player']> = [];
    engine.onEvent((e) => {
      if (e.type === 'PLAYER_STATE') {
        playerEvents.push(e.player);
      }
    });
    engine.connect();

    const stbPrograms = engine.getEpgPrograms('ch_stb');
    const liveProg = stbPrograms.find((p) => p.id === 'epg_ch_stb_live')!;
    const nextProg = stbPrograms.find((p) => p.id === 'epg_ch_stb_next')!;
    expect(engine.getPlayerSnapshot().programId).toBe(liveProg.id);

    // Advance clock past live program endMs
    now = liveProg.endMs + 1000;
    const updated = engine.sync();
    expect(updated.programId).toBe(nextProg.id);
    expect(updated.title).toBe('Звернення Президента');
    expect(playerEvents.at(-1)?.programId).toBe(nextProg.id);
    expect(playerEvents.at(-1)?.title).toBe('Звернення Президента');
  });

  it('rejects out-of-window seeks and supports txId fault injection rollback', () => {
    let now = DEFAULT_DEMO_ANCHOR_MS;
    const engine = new MockCoreEngine({
      nowMs: () => now,
      latencyMs: 0,
      autoStartTimers: false,
    });

    const events: CoreEvent[] = [];
    engine.onEvent((e) => events.push(e));
    engine.connect();

    const welcome = events.find((e) => e.type === 'WELCOME') as Extract<
      CoreEvent,
      { type: 'WELCOME' }
    >;
    let optimistic = createOptimisticTimelineStore(welcome.player, now);

    // Out of window seek on ch_stb (> 168h ago)
    const badSeekCmd: ClientCommand = {
      type: 'SEEK_TO',
      txId: optimistic.allocateTxId(),
      targetMs: now - 200 * 3_600_000,
    };
    optimistic = {
      ...optimistic,
      ...enqueueOptimisticCommand(optimistic.getState(), badSeekCmd, now),
    };
    // Test via store methods directly
    const store = createOptimisticTimelineStore(welcome.player, now);
    const tx1 = store.allocateTxId();
    const cmd1: ClientCommand = {
      type: 'SEEK_TO',
      txId: tx1,
      targetMs: now - 200 * 3_600_000,
    };
    store.enqueue(cmd1, now);
    engine.sendCommand(cmd1);

    const err1 = events.find(
      (e): e is Extract<CoreEvent, { type: 'COMMAND_ERROR' }> =>
        e.type === 'COMMAND_ERROR' && e.txId === tx1
    );
    expect(err1?.code).toBe('OUT_OF_WINDOW');
    store.onCommandError(err1!);
    expect(store.getEffectiveSnapshot().hasPendingTx).toBe(false);
    expect(store.getEffectiveSnapshot().snapshot.mode).toBe('live');

    // Non-archive channel ch_plusplus rejects archive seek
    engine.sendCommand({ type: 'PLAY_CHANNEL', txId: 10, channelId: 'ch_plusplus' });
    const txBadArchive = 11;
    engine.sendCommand({
      type: 'SEEK_TO',
      txId: txBadArchive,
      targetMs: now - 60_000,
    });
    const errNonArch = events.find(
      (e): e is Extract<CoreEvent, { type: 'COMMAND_ERROR' }> =>
        e.type === 'COMMAND_ERROR' && e.txId === txBadArchive
    );
    expect(errNonArch?.code).toBe('OUT_OF_WINDOW');

    // Inject fault on next command and verify strict txId preservation
    engine.sendCommand({
      type: 'INJECT_MOCK_FAULT',
      fault: 'next_command_error',
      code: 'DRM_FAILED',
    });
    const txFault = 12;
    const prePause = engine.getPlayerSnapshot().paused;
    engine.sendCommand({ type: 'SET_PAUSED', txId: txFault, paused: !prePause });
    const errFault = events.find(
      (e): e is Extract<CoreEvent, { type: 'COMMAND_ERROR' }> =>
        e.type === 'COMMAND_ERROR' && e.txId === txFault
    );
    expect(errFault?.code).toBe('DRM_FAILED');
    expect(engine.getPlayerSnapshot().paused).toBe(prePause);

    // Subsequent command succeeds normally
    engine.sendCommand({ type: 'SET_PAUSED', txId: 13, paused: true });
    expect(engine.getPlayerSnapshot().paused).toBe(true);
    expect(engine.getPlayerSnapshot().lastAckTxId).toBe(13);

    // Ensure applyPlayerSnapshot / applyCommandError compile and interoperate cleanly
    const rolled = applyCommandError(store.getState(), err1!);
    const acked = applyPlayerSnapshot(rolled, engine.getPlayerSnapshot(), now);
    expect(acked.confirmedSnapshot.lastAckTxId).toBe(13);
  });

  it('blocks comingSoon episodes with STREAM_UNAVAILABLE and resolves Next Up episode', () => {
    const now = DEFAULT_DEMO_ANCHOR_MS;
    const engine = new MockCoreEngine({
      nowMs: () => now,
      latencyMs: 0,
      autoStartTimers: false,
    });
    const events: CoreEvent[] = [];
    engine.onEvent((e) => events.push(e));
    engine.connect();

    // Unreleased episode blocked
    engine.sendCommand({
      type: 'PLAY_CONTENT',
      txId: 20,
      source: 'vod',
      contentId: 'vod_spijmaty',
      episodeId: 'ep_sk_s1e4',
    });
    const err = events.find(
      (e): e is Extract<CoreEvent, { type: 'COMMAND_ERROR' }> =>
        e.type === 'COMMAND_ERROR' && e.txId === 20
    );
    expect(err?.code).toBe('STREAM_UNAVAILABLE');

    // Playing series without episodeId uses Next Up (ep_sk_s1e2 at 14m from initial resumePositions)
    engine.sendCommand({
      type: 'PLAY_CONTENT',
      txId: 21,
      source: 'vod',
      contentId: 'vod_spijmaty',
    });
    const snap = engine.getPlayerSnapshot();
    expect(snap.mode).toBe('vod');
    expect(snap.episodeId).toBe('ep_sk_s1e2');
    expect(snap.positionMs).toBe(14 * 60_000);
    expect(snap.drmProtected).toBe(true);

    // Step next episode -> ep_sk_s1e3, then step next again -> OUT_OF_WINDOW (skips comingSoon ep_sk_s1e4)
    engine.sendCommand({ type: 'STEP_PROGRAM', txId: 22, direction: 'next' });
    expect(engine.getPlayerSnapshot().episodeId).toBe('ep_sk_s1e3');

    engine.sendCommand({ type: 'STEP_PROGRAM', txId: 23, direction: 'next' });
    const errNext = events.find(
      (e): e is Extract<CoreEvent, { type: 'COMMAND_ERROR' }> =>
        e.type === 'COMMAND_ERROR' && e.txId === 23
    );
    expect(errNext?.code).toBe('OUT_OF_WINDOW');
  });

  it('handles CATALOG_SLICE metadata, YouTube folders, MOCK_SIMULATE_CAST, CEC, STOP_PLAYBACK, and secret-free ONBOARDING_ACTION', () => {
    const now = DEFAULT_DEMO_ANCHOR_MS;
    const engine = new MockCoreEngine({
      nowMs: () => now,
      latencyMs: 0,
      autoStartTimers: false,
      initialLang: 'uk',
    });
    const events: CoreEvent[] = [];
    engine.onEvent((e) => events.push(e));
    engine.connect();

    // Load 9-tab SWEET.TV channels filtered by g:kids
    engine.sendCommand({
      type: 'LOAD_CATALOG',
      source: 'sweettv',
      section: 'channels',
      filter: 'g:kids',
    });
    const chSlice = events.find(
      (e): e is Extract<CoreEvent, { type: 'CATALOG_SLICE' }> =>
        e.type === 'CATALOG_SLICE' && e.source === 'sweettv' && e.section === 'channels'
    )!;
    expect(chSlice.categories?.map((c) => c.id)).toEqual([
      'main',
      'g:cinema',
      'g:knowledge',
      'g:kids',
      'g:sport',
      'g:news',
      'g:music',
      'fast',
      'all',
    ]);
    expect(chSlice.items.map((i) => i.id)).toEqual(['ch_plusplus']);

    // Load YouTube playlist folder children
    engine.sendCommand({
      type: 'LOAD_CATALOG',
      source: 'youtube',
      section: 'playlists',
      folderId: 'yt_pl_documentary',
    });
    const ytFolderSlice = events.find(
      (e): e is Extract<CoreEvent, { type: 'CATALOG_SLICE' }> =>
        e.type === 'CATALOG_SLICE' && e.folderId === 'yt_pl_documentary'
    )!;
    expect(ytFolderSlice.items).toHaveLength(4);

    // MOCK_SIMULATE_CAST & CAST_CONTROL
    engine.sendCommand({ type: 'MOCK_SIMULATE_CAST', owner: 'airplay' });
    expect(engine.getCastState().owner).toBe('airplay');
    expect(engine.getCastState().pinCode).toBeTruthy();
    engine.sendCommand({ type: 'CAST_CONTROL', txId: 30, action: 'return_shell' });
    expect(engine.getCastState().owner).toBe('shell');

    // CEC standby & wake
    engine.sendCommand({ type: 'CEC_CONTROL', txId: 31, action: 'standby' });
    expect(engine.getSystemState().cecState).toBe('standby');
    expect(engine.getCastState().owner).toBe('standby');
    engine.sendCommand({ type: 'CEC_CONTROL', txId: 32, action: 'wake' });
    expect(engine.getSystemState().cecState).toBe('on');
    expect(engine.getCastState().owner).toBe('shell');

    // ONBOARDING_ACTION (signin + keys wizard, secret-free)
    engine.sendCommand({
      type: 'ONBOARDING_ACTION',
      txId: 33,
      service: 'sweettv',
      flow: 'signin',
      action: 'start',
    });
    engine.sendCommand({
      type: 'ONBOARDING_ACTION',
      txId: 34,
      service: 'youtube',
      flow: 'keys',
      action: 'start',
    });
    engine.sendCommand({
      type: 'ONBOARDING_ACTION',
      txId: 35,
      service: 'youtube',
      flow: 'keys',
      action: 'tick_toggle',
      tickId: 'AIzaSyFakeSecret1234567890',
    });
    engine.sendCommand({
      type: 'ONBOARDING_ACTION',
      txId: 36,
      service: 'youtube',
      flow: 'keys',
      action: 'keys_validated',
      checks: { key: true, clientId: true, secret: true },
    });
    const lastOnboarding = events
      .filter(
        (e): e is Extract<CoreEvent, { type: 'ONBOARDING_STATE' }> =>
          e.type === 'ONBOARDING_STATE'
      )
      .at(-1)!;
    expect(containsSecretPattern(JSON.stringify(lastOnboarding))).toBe(false);
    expect(
      lastOnboarding.docs.find((d) => d.flow === 'keys')?.state
    ).toBe('done');

    // STOP_PLAYBACK resets context to idle
    engine.sendCommand({ type: 'STOP_PLAYBACK', txId: 37 });
    const idle = engine.getPlayerSnapshot();
    expect(idle.mode).toBe('idle');
    expect(idle.channelId).toBeNull();
    expect(idle.contentId).toBeNull();
    expect(idle.drmProtected).toBe(false);
  });

  it('handles 0x01 touch delta -> KEY_INPUT/pointer and 0x02 preview capture round-trip + bridge adapter', async () => {
    const now = DEFAULT_DEMO_ANCHOR_MS;
    const engine = new MockCoreEngine({
      nowMs: () => now,
      latencyMs: 0,
      autoStartTimers: false,
    });

    const bridgeEvents: TvOsHostEvent[] = [];
    const flushedOps: SceneOp[][] = [];
    const bridge = engine.createBridgeAdapter((ops) => flushedOps.push(ops));
    bridge.onEvent((evt) => bridgeEvents.push(evt));

    engine.connect();
    expect(bridgeEvents.some((e) => e.type === 'WELCOME')).toBe(true);

    // 0x01 touch delta tap -> OK, rightClick -> BACK, scroll -> DOWN
    engine.sendTouchDelta({
      tap: true,
      phaseEnd: true,
      rightClick: false,
      scroll: false,
      dx: 120,
      dy: -40,
    });
    expect(engine.getPointerState().x).toBe(1080);
    expect(engine.getPointerState().y).toBe(500);

    engine.sendTouchDelta({
      tap: false,
      phaseEnd: true,
      rightClick: true,
      scroll: false,
      dx: 0,
      dy: 0,
    });
    engine.sendTouchDelta({
      tap: false,
      phaseEnd: true,
      rightClick: false,
      scroll: true,
      dx: 0,
      dy: 30,
    });

    const keys = bridgeEvents
      .filter((e): e is Extract<TvOsHostEvent, { type: 'KEY_INPUT' }> => e.type === 'KEY_INPUT')
      .map((e) => e.key);
    expect(keys).toEqual(['OK', 'BACK', 'DOWN']);

    // 0x02 preview frame capture round-trip with drmMasked = true during SWEET.TV live
    const fakeJpeg = new Uint8Array([0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, 0xff, 0xd9]);
    engine.setPreviewCapturer(() => fakeJpeg);

    const previewFrames: PreviewFrame[] = [];
    engine.onPreviewFrame((f) => previewFrames.push(f));

    engine.sendCommand({ type: 'SET_PREVIEW_STREAM', enabled: true, fps: 15 });
    await Promise.resolve();
    await Promise.resolve();

    expect(previewFrames).toHaveLength(1);
    expect(previewFrames[0].drmMasked).toBe(true);
    expect(previewFrames[0].jpeg).toEqual(fakeJpeg);

    // Switch to YouTube (non-DRM) and capture again -> drmMasked = false
    engine.sendCommand({
      type: 'PLAY_CONTENT',
      txId: 50,
      source: 'youtube',
      contentId: 'yt_carpathians_4k',
    });
    const ytFrame = await engine.capturePreviewOnce();
    expect(ytFrame?.drmMasked).toBe(false);

    bridge.flushOps([[10, 1]]);
    expect(flushedOps).toEqual([[[10, 1]]]);
    engine.disconnect();
  });

  it('keeps 1080p at 1.25x, drops to 720p at 1.5x/2x, resets at liveEdge, and blocks direct comingSoon contentId', () => {
    let now = DEFAULT_DEMO_ANCHOR_MS;
    const engine = new MockCoreEngine({
      nowMs: () => now,
      latencyMs: 0,
      autoStartTimers: false,
    });
    const events: CoreEvent[] = [];
    engine.onEvent((e) => events.push(e));
    engine.connect();

    // Seek into archive and test 1.25x (stays 1080p) vs 1.5x (> 1.25 drops to 720p)
    engine.sendCommand({ type: 'SEEK_TO', txId: 60, targetMs: now - 5_000 });
    engine.sendCommand({ type: 'SET_SPEED', txId: 61, speed: 1.25 });
    expect(engine.getPlayerSnapshot().abrCap).toBe('1080p');

    // Catch up to liveEdge at 1.25x: 20_000ms * 0.25 = 5_000ms
    now += 20_000;
    const synced125 = engine.sync();
    expect(synced125.mode).toBe('live');
    expect(synced125.speed).toBe(1);

    // Seek into archive and test 1.5x -> drops to 720p, then catches liveEdge -> resets to 1080p & 1x
    engine.sendCommand({ type: 'SEEK_TO', txId: 62, targetMs: now - 5_000 });
    engine.sendCommand({ type: 'SET_SPEED', txId: 63, speed: 1.5 });
    expect(engine.getPlayerSnapshot().abrCap).toBe('720p');

    now += 10_000;
    const synced15 = engine.sync();
    expect(synced15.mode).toBe('live');
    expect(synced15.speed).toBe(1);
    expect(synced15.abrCap).toBe('1080p');

    // Direct episodeId passed as contentId for comingSoon episode must still block
    engine.sendCommand({
      type: 'PLAY_CONTENT',
      txId: 64,
      source: 'vod',
      contentId: 'ep_mc_14_13',
    });
    const comingSoonErr = events.find(
      (e): e is Extract<CoreEvent, { type: 'COMMAND_ERROR' }> =>
        e.type === 'COMMAND_ERROR' && e.txId === 64
    );
    expect(comingSoonErr?.code).toBe('STREAM_UNAVAILABLE');

    // GOCSPX secret injected via tickId is also stripped
    engine.sendCommand({
      type: 'ONBOARDING_ACTION',
      txId: 65,
      service: 'youtube',
      flow: 'keys',
      action: 'tick_toggle',
      tickId: 'GOCSPX-LeakedSecretValue999',
    });
    const lastOb = events
      .filter((e): e is Extract<CoreEvent, { type: 'ONBOARDING_STATE' }> => e.type === 'ONBOARDING_STATE')
      .at(-1)!;
    expect(containsSecretPattern(JSON.stringify(lastOb))).toBe(false);

    engine.disconnect();
  });

  it('localizes createDemoOnboardingDoc and getCatalogMeta across ru, uk, and en, and regenerates on SET_SYSTEM_PREF lang change', () => {
    const now = DEFAULT_DEMO_ANCHOR_MS;

    // Direct helper parameterization checks across ru, uk, en
    const ytRu = createDemoOnboardingDoc('youtube', 'signin', now, 'ru');
    const ytUk = createDemoOnboardingDoc('youtube', 'signin', now, 'uk');
    const ytEn = createDemoOnboardingDoc('youtube', 'signin', now, 'en');
    expect(ytRu.title.tv).toBe('Вход в YouTube');
    expect(ytUk.title.tv).toBe('Вхід у YouTube');
    expect(ytEn.title.tv).toBe('Sign in to YouTube');
    expect(ytEn.steps[0].tv).toContain('Open google.com/device');

    const keysRu = createDemoOnboardingDoc('youtube', 'keys', now, 'ru');
    const keysEn = createDemoOnboardingDoc('youtube', 'keys', now, 'en');
    expect(keysRu.items?.[0].label).not.toBe(keysEn.items?.[0].label);

    const metaRu = getCatalogMeta('sweettv', 'channels', 'ru');
    const metaUk = getCatalogMeta('sweettv', 'channels', 'uk');
    const metaEn = getCatalogMeta('sweettv', 'channels', 'en');
    expect(metaRu.categories[0].label).toBe('Основные');
    expect(metaUk.categories[0].label).toBe('Основні');
    expect(metaEn.categories[0].label).toBe('Main');
    expect(metaEn.sortModes[0].label).toBe('Popular');

    // Engine integration: full 168h archive window + dynamic lang switching
    const engine = new MockCoreEngine({
      nowMs: () => now,
      latencyMs: 0,
      autoStartTimers: false,
      initialLang: 'ru',
    });
    const events: CoreEvent[] = [];
    engine.onEvent((e) => events.push(e));
    engine.connect();

    const welcome = events.find(
      (e): e is Extract<CoreEvent, { type: 'WELCOME' }> => e.type === 'WELCOME'
    )!;
    expect(welcome.player.window.maxSeekMs - welcome.player.window.minSeekMs).toBe(
      168 * 3_600_000
    );

    // Load catalog in ru, start onboarding & advance 1 step
    engine.sendCommand({
      type: 'LOAD_CATALOG',
      source: 'sweettv',
      section: 'channels',
      filter: 'main',
    });
    engine.sendCommand({
      type: 'ONBOARDING_ACTION',
      txId: 70,
      service: 'youtube',
      flow: 'signin',
      action: 'start',
    });
    engine.sendCommand({
      type: 'ONBOARDING_ACTION',
      txId: 71,
      service: 'youtube',
      flow: 'signin',
      action: 'step_next',
    });
    const ruOb = events
      .filter((e): e is Extract<CoreEvent, { type: 'ONBOARDING_STATE' }> => e.type === 'ONBOARDING_STATE')
      .at(-1)!;
    const savedCode = ruOb.docs[0].code;
    expect(ruOb.docs[0].title.tv).toBe('Вход в YouTube');
    expect(ruOb.docs[0].step).toBe(1);

    // Switch language to 'uk' then 'en' via SET_SYSTEM_PREF and verify secret-stripping across all locales
    engine.sendCommand({
      type: 'ONBOARDING_ACTION',
      txId: 71_5,
      service: 'youtube',
      flow: 'keys',
      action: 'start',
    });
    engine.sendCommand({
      type: 'ONBOARDING_ACTION',
      txId: 71_6,
      service: 'youtube',
      flow: 'keys',
      action: 'tick_toggle',
      tickId: 'AIzaSySecretLeakAttempt123',
    });

    for (const [stepTx, lang, expectedTitle] of [
      [72, 'uk', 'Вхід у YouTube'],
      [72_5, 'en', 'Sign in to YouTube'],
      [72_6, 'ru', 'Вход в YouTube'],
    ] as const) {
      engine.sendCommand({ type: 'SET_SYSTEM_PREF', txId: stepTx, lang });
      const ob = events
        .filter((e): e is Extract<CoreEvent, { type: 'ONBOARDING_STATE' }> => e.type === 'ONBOARDING_STATE')
        .at(-1)!;
      expect(ob.docs[0].title.tv).toBe(expectedTitle);
      expect(containsSecretPattern(JSON.stringify(ob))).toBe(false);
    }

    // Re-switch to 'en' to assert chip/catalog assertions below
    engine.sendCommand({ type: 'SET_SYSTEM_PREF', txId: 72_7, lang: 'en' });

    const sysAfter = events
      .filter((e): e is Extract<CoreEvent, { type: 'SYSTEM_STATE' }> => e.type === 'SYSTEM_STATE')
      .at(-1)!;
    expect(sysAfter.system.lang).toBe('en');

    const enOb = events
      .filter((e): e is Extract<CoreEvent, { type: 'ONBOARDING_STATE' }> => e.type === 'ONBOARDING_STATE')
      .at(-1)!;
    expect(enOb.docs[0].title.tv).toBe('Sign in to YouTube');
    expect(enOb.docs[0].title.phone).toBe('Connect YouTube account');
    expect(enOb.docs[0].step).toBe(1);
    expect(enOb.docs[0].code).toBe(savedCode);
    expect(enOb.docs[0].chips?.[0][0].s).toBe('done');
    expect(enOb.docs[0].chips?.[0][1].s).toBe('now');

    const enCatalog = events
      .filter((e): e is Extract<CoreEvent, { type: 'CATALOG_SLICE' }> => e.type === 'CATALOG_SLICE')
      .at(-1)!;
    expect(enCatalog.categories?.[0].label).toBe('Main');
    expect(enCatalog.sortModes?.[0].label).toBe('Popular');

    // Switch to 24h archive channel and verify full 24h window
    engine.sendCommand({ type: 'PLAY_CHANNEL', txId: 73, channelId: 'ch_eurosport1' });
    const euroSnap = engine.getPlayerSnapshot();
    expect(euroSnap.window.maxSeekMs - euroSnap.window.minSeekMs).toBe(24 * 3_600_000);

    engine.disconnect();
  });

  it('handles LOAD_VOD_DETAIL, SEND_TEXT validation/secrets, and -7..+3 day SUBSCRIBE_EPG slicing', () => {
    const now = DEFAULT_DEMO_ANCHOR_MS;
    const DAY_MS = 24 * 3_600_000;
    const engine = new MockCoreEngine({
      nowMs: () => now,
      latencyMs: 0,
      autoStartTimers: false,
    });
    const events: CoreEvent[] = [];
    engine.onEvent((e) => events.push(e));
    engine.connect();

    // 1. LOAD_VOD_DETAIL for series returns populated seasons & episodes
    engine.sendCommand({
      type: 'LOAD_VOD_DETAIL',
      txId: 80,
      appId: 'sweettv',
      itemId: 'vod_spijmaty',
    });
    const seriesDetail = events.find(
      (e): e is Extract<CoreEvent, { type: 'VOD_DETAIL' }> =>
        e.type === 'VOD_DETAIL' && e.txId === 80
    );
    expect(seriesDetail?.appId).toBe('sweettv');
    expect(seriesDetail?.item.seasons?.length).toBeGreaterThan(0);
    expect(seriesDetail?.item.seasons?.[0].episodes.length).toBeGreaterThan(0);

    // LOAD_VOD_DETAIL for missing item emits COMMAND_ERROR
    engine.sendCommand({
      type: 'LOAD_VOD_DETAIL',
      txId: 81,
      appId: 'sweettv',
      itemId: 'missing_item_999',
    });
    const missingErr = events.find(
      (e): e is Extract<CoreEvent, { type: 'COMMAND_ERROR' }> =>
        e.type === 'COMMAND_ERROR' && e.txId === 81
    );
    expect(missingErr?.code).toBe('STREAM_UNAVAILABLE');

    // 2. SEND_TEXT valid <= 160 chars broadcasts TEXT_INPUT
    engine.sendCommand({
      type: 'SEND_TEXT',
      txId: 82,
      text: 'МастерШеф 14',
      submit: true,
    });
    const textEvt = events.find(
      (e): e is Extract<CoreEvent, { type: 'TEXT_INPUT' }> =>
        e.type === 'TEXT_INPUT' && e.txId === 82
    );
    expect(textEvt).toEqual({
      type: 'TEXT_INPUT',
      txId: 82,
      text: 'МастерШеф 14',
      submit: true,
    });

    // SEND_TEXT > 160 chars rejected with COMMAND_ERROR
    engine.sendCommand({
      type: 'SEND_TEXT',
      txId: 83,
      text: 'x'.repeat(161),
      submit: false,
    });
    const tooLongErr = events.find(
      (e): e is Extract<CoreEvent, { type: 'COMMAND_ERROR' }> =>
        e.type === 'COMMAND_ERROR' && e.txId === 83
    );
    expect(tooLongErr?.code).toBe('INVALID_COMMAND');

    // SEND_TEXT with secret pattern rejected without echoing secret
    const fakeSecret = 'AIzaSyMockSecretValue123456';
    engine.sendCommand({
      type: 'SEND_TEXT',
      txId: 84,
      text: fakeSecret,
      submit: true,
    });
    const secretErr = events.find(
      (e): e is Extract<CoreEvent, { type: 'COMMAND_ERROR' }> =>
        e.type === 'COMMAND_ERROR' && e.txId === 84
    );
    expect(secretErr?.code).toBe('INVALID_COMMAND');
    expect(JSON.stringify(events)).not.toContain('AIzaSyMockSecretValue');

    // 3. Multi-day SUBSCRIBE_EPG slicing (-7..+3 days)
    events.length = 0;
    engine.sendCommand({
      type: 'SUBSCRIBE_EPG',
      channelIds: ['ch_stb'],
      fromMs: now + 2 * DAY_MS,
      toMs: now + 3 * DAY_MS,
    });
    const futureSlice = events.find(
      (e): e is Extract<CoreEvent, { type: 'EPG_SLICE' }> =>
        e.type === 'EPG_SLICE' && e.channelId === 'ch_stb'
    )!;
    expect(futureSlice.programs.length).toBeGreaterThan(0);
    expect(
      futureSlice.programs.every(
        (p) => p.endMs >= now + 2 * DAY_MS && p.startMs <= now + 3 * DAY_MS
      )
    ).toBe(true);
    expect(futureSlice.programs.every((p) => p.canArchive === false)).toBe(true);

    events.length = 0;
    engine.sendCommand({
      type: 'SUBSCRIBE_EPG',
      channelIds: ['ch_stb'],
      fromMs: now - 7 * DAY_MS,
      toMs: now - 6 * DAY_MS,
    });
    const pastSlice = events.find(
      (e): e is Extract<CoreEvent, { type: 'EPG_SLICE' }> =>
        e.type === 'EPG_SLICE' && e.channelId === 'ch_stb'
    )!;
    expect(pastSlice.programs.length).toBeGreaterThan(0);
    expect(
      pastSlice.programs.every(
        (p) => p.endMs >= now - 7 * DAY_MS && p.startMs <= now - 6 * DAY_MS
      )
    ).toBe(true);

    engine.disconnect();
  });
});
