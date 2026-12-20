// @vitest-environment jsdom
import React, { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { ClientCommand, CoreEvent, CoreTransport } from '@tvos/protocol';
import {
  MockCoreEngine,
  WebSocketTransport,
  createTransport,
} from '@tvos/mock-core';
import {
  PhoneImageCache,
  PhoneRemoteApp,
  resolvePhoneRemoteLocation,
} from '../src/index.js';

(globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

function byTestId(container: HTMLElement, id: string): HTMLElement {
  const el = container.querySelector<HTMLElement>(`[data-testid="${id}"]`);
  if (!el) {
    throw new Error(`Element [data-testid="${id}"] not found`);
  }
  return el;
}

function queryTestId(container: HTMLElement, id: string): HTMLElement | null {
  return container.querySelector<HTMLElement>(`[data-testid="${id}"]`);
}

function click(el: Element): void {
  act(() => {
    el.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
  });
}

function setInputValue(input: HTMLInputElement, value: string): void {
  const setter = Object.getOwnPropertyDescriptor(
    HTMLInputElement.prototype,
    'value'
  )?.set;
  act(() => {
    setter?.call(input, value);
    input.dispatchEvent(new Event('input', { bubbles: true }));
    input.dispatchEvent(new Event('change', { bubbles: true }));
  });
}

describe('PhoneRemoteApp', () => {
  let container: HTMLDivElement;
  let root: Root | null = null;
  let engine: MockCoreEngine | null = null;

  beforeEach(() => {
    container = document.createElement('div');
    document.body.appendChild(container);
  });

  afterEach(() => {
    vi.useRealTimers();
    if (root) {
      act(() => {
        root!.unmount();
      });
      root = null;
    }
    engine?.disconnect();
    engine = null;
    container.remove();
  });

  function mountApp(opts?: {
    latencyMs?: number;
    nowMs?: () => number;
    baseHttpUrl?: string;
    imageCache?: PhoneImageCache;
  }) {
    engine = new MockCoreEngine({
      latencyMs: opts?.latencyMs ?? 0,
      autoStartTimers: false,
      nowMs: opts?.nowMs,
    });
    const sentCommands: ClientCommand[] = [];
    const origSend = engine.sendCommand.bind(engine);
    vi.spyOn(engine, 'sendCommand').mockImplementation((cmd) => {
      sentCommands.push(cmd);
      origSend(cmd);
    });

    const receivedEvents: CoreEvent[] = [];
    engine.onEvent((evt) => receivedEvents.push(evt));

    act(() => {
      root = createRoot(container);
      root.render(
        <PhoneRemoteApp
          transport={engine!}
          initialLocale="ru"
          baseHttpUrl={opts?.baseHttpUrl}
          imageCache={opts?.imageCache}
        />
      );
    });

    return { engine, sentCommands, receivedEvents };
  }

  it('renders header pill, resolveCacheUri compact bar, and opens Now-Playing Drawer Sheet', () => {
    mountApp();

    const statusPill = byTestId(container, 'header-status-pill');
    expect(statusPill.textContent).toContain('Играет:');

    const compactBar = byTestId(container, 'compact-nowbar');
    const thumb = compactBar.querySelector('img') as HTMLImageElement;
    expect(thumb.src).toContain('data:image/svg+xml');

    expect(queryTestId(container, 'now-playing-sheet')).toBeNull();
    click(compactBar);

    const sheet = byTestId(container, 'now-playing-sheet');
    expect(byTestId(sheet, 'sheet-title').textContent?.length).toBeGreaterThan(0);
    expect(byTestId(sheet, 'sheet-meta').textContent).toContain('SWEET.TV');

    // EPG ticks capped at <= 12 and spaced >= 3% horizontally; start/end labels never identical
    const ticks = Array.from(sheet.querySelectorAll<HTMLElement>('[data-testid="epg-boundary-tick"]'));
    expect(ticks.length).toBeGreaterThan(0);
    expect(ticks.length).toBeLessThanOrEqual(12);
    const pcts = ticks.map((el) => parseFloat(el.style.left));
    for (let i = 1; i < pcts.length; i += 1) {
      expect(pcts[i] - pcts[i - 1]).toBeGreaterThanOrEqual(3);
    }
    const startLbl = byTestId(sheet, 'scrubber-start-label').textContent;
    const endLbl = byTestId(sheet, 'scrubber-end-label').textContent;
    expect(startLbl).not.toBe(endLbl);

    // Mute icon is distinct from Vol+ icon
    expect(byTestId(sheet, 'vol-mute-btn').innerHTML).not.toBe(
      byTestId(sheet, 'vol-up-btn').innerHTML
    );

    expect(byTestId(sheet, 'from-start-btn')).toBeTruthy();
    expect(byTestId(sheet, 'go-live-btn')).toBeTruthy();
    expect(byTestId(sheet, 'speed-btn-2')).toBeTruthy();
    expect(byTestId(sheet, 'player-stop-btn')).toBeTruthy();
    expect(byTestId(sheet, 'player-close-btn')).toBeTruthy();
  });

  it('coalesces rapid -15s taps over 0.6s and rolls back optimistic txId on COMMAND_ERROR', () => {
    vi.useFakeTimers();
    const fixedNow = Date.UTC(2026, 2, 15, 18, 30, 0);
    vi.setSystemTime(fixedNow);

    const { engine: eng, sentCommands } = mountApp({
      latencyMs: 80,
      nowMs: () => Date.now(),
    });

    click(byTestId(container, 'compact-nowbar'));
    const seekBack = byTestId(container, 'seek-back-btn');

    // Three rapid taps within 0.6s window
    click(seekBack);
    act(() => {
      vi.advanceTimersByTime(150);
    });
    click(seekBack);
    act(() => {
      vi.advanceTimersByTime(150);
    });
    click(seekBack);

    expect(byTestId(container, 'coalesced-seek-badge').textContent).toBe('−45с');
    expect(sentCommands.filter((c) => c.type === 'SEEK_TO')).toHaveLength(0);

    // After 600ms quiet period, a single SEEK_TO fires
    act(() => {
      vi.advanceTimersByTime(600);
    });
    const seeks = sentCommands.filter((c) => c.type === 'SEEK_TO');
    expect(seeks).toHaveLength(1);
    expect(seeks[0].targetMs).toBe(fixedNow - 45_000);

    // Advance past mock latency so archive mode settles
    act(() => {
      vi.advanceTimersByTime(100);
    });
    expect(eng.getPlayerSnapshot().mode).toBe('archive');
    const preFaultPos = eng.getPlayerSnapshot().positionMs;

    // Inject fault on next txId command, trigger From start, verify optimistic hold & rollback
    eng.sendCommand({
      type: 'INJECT_MOCK_FAULT',
      fault: 'next_command_error',
      code: 'OUT_OF_WINDOW',
    });

    const railBefore = Number(byTestId(container, 'scrubber-rail').getAttribute('aria-valuenow'));
    click(byTestId(container, 'from-start-btn'));
    // Optimistic pending state is held immediately (scrubber jumps to program start) before server error arrives
    expect(queryTestId(container, 'optimistic-pending')).not.toBeNull();
    const railOptimistic = Number(byTestId(container, 'scrubber-rail').getAttribute('aria-valuenow'));
    expect(railOptimistic).toBeLessThan(railBefore);

    // Error arrives after 80ms latency -> rolls back optimistic state & shows toast
    act(() => {
      vi.advanceTimersByTime(100);
    });
    expect(queryTestId(container, 'optimistic-pending')).toBeNull();
    expect(byTestId(container, 'error-toast').textContent).toContain('За пределами архива');
    const railRolledBack = Number(byTestId(container, 'scrubber-rail').getAttribute('aria-valuenow'));
    expect(railRolledBack).toBeGreaterThanOrEqual(railBefore);
    // Engine state rolled back (only +100ms wall-clock archive advance occurred)
    expect(eng.getPlayerSnapshot().positionMs).toBe(preFaultPos + 100);
  });

  it('engages Fine scrub x10 on vertical drag |dy| > 36px and commits 80ms pre-lift buffer', () => {
    vi.useFakeTimers();
    const fixedNow = Date.UTC(2026, 2, 15, 18, 30, 0);
    vi.setSystemTime(fixedNow);

    const { sentCommands } = mountApp({ nowMs: () => Date.now() });
    click(byTestId(container, 'compact-nowbar'));

    const rail = byTestId(container, 'scrubber-rail');
    vi.spyOn(rail, 'getBoundingClientRect').mockReturnValue({
      x: 0,
      y: 100,
      left: 0,
      top: 100,
      width: 300,
      height: 36,
      right: 300,
      bottom: 136,
      toJSON: () => ({}),
    });

    const PointerEvt = window.PointerEvent ?? window.MouseEvent;
    act(() => {
      rail.dispatchEvent(
        new PointerEvt('pointerdown', {
          bubbles: true,
          clientX: 150,
          clientY: 118,
        })
      );
    });

    // Drag horizontally and vertically |dy| = 50 > 36px -> Fine scrub x10
    act(() => {
      vi.advanceTimersByTime(40);
      rail.dispatchEvent(
        new PointerEvt('pointermove', {
          bubbles: true,
          clientX: 120,
          clientY: 168,
        })
      );
    });
    expect(byTestId(container, 'scrubber-center-label').textContent).toContain('×10');

    // Jitter move right before finger lift (within 80ms window) -> 80ms pre-lift sample should be chosen
    act(() => {
      vi.advanceTimersByTime(100);
      rail.dispatchEvent(
        new PointerEvt('pointermove', {
          bubbles: true,
          clientX: 250,
          clientY: 168,
        })
      );
      vi.advanceTimersByTime(20);
      rail.dispatchEvent(
        new PointerEvt('pointerup', {
          bubbles: true,
          clientX: 250,
          clientY: 168,
        })
      );
    });

    const seeks = sentCommands.filter(
      (c): c is Extract<ClientCommand, { type: 'SEEK_TO' }> => c.type === 'SEEK_TO'
    );
    expect(seeks).toHaveLength(1);
    // Should commit the sample at x=120 (before the 20ms-old x=250 lift jitter)
    expect(seeks[0].targetMs).toBeLessThan(fixedNow - 80 * 3_600_000);
  });

  it('sets speed 2x with 720p ABR notice and disables speed on non-seekable channels', () => {
    const { engine: eng } = mountApp();

    click(byTestId(container, 'compact-nowbar'));
    click(byTestId(container, 'speed-btn-2'));

    expect(eng.getPlayerSnapshot().speed).toBe(2);
    expect(eng.getPlayerSnapshot().abrCap).toBe('720p');
    expect(byTestId(container, 'abr-720-badge')).toBeTruthy();

    // Switch to non-seekable channel (ch_plusplus, archiveHours: 0)
    act(() => {
      eng.sendCommand({
        type: 'PLAY_CHANNEL',
        txId: 99,
        channelId: 'ch_plusplus',
      });
    });

    const speed2Btn = byTestId(container, 'speed-btn-2') as HTMLButtonElement;
    expect(speed2Btn.disabled).toBe(true);
    // Start and end labels remain distinct on 0h-archive channels
    expect(byTestId(container, 'scrubber-start-label').textContent).not.toBe(
      byTestId(container, 'scrubber-end-label').textContent
    );
  });

  it('dispatches 0x01 touchpad deltas, uses 4-col quick keys without Search, clears touchbar on Home/Idle/Cast, and renders 0x02 drmMasked shield', async () => {
    const { engine: eng } = mountApp();
    const touchSpy = vi.spyOn(eng, 'sendTouchDelta');

    click(byTestId(container, 'nav-tab-remote'));

    // 4-column quick-keys row omits duplicate Search button
    const quickKeys = byTestId(container, 'remote-quick-keys');
    expect(quickKeys.querySelectorAll('button')).toHaveLength(4);
    expect(queryTestId(container, 'remote-key-search')).toBeNull();

    // Contextual Touch Bar shows localized section label and clears on Home
    expect(byTestId(container, 'touchbar-section-label').textContent).toContain('ТВ-каналы');
    expect(byTestId(container, 'touchbar-section-label').textContent).not.toContain('channels');
    click(byTestId(container, 'remote-key-home'));
    expect(queryTestId(container, 'contextual-touchbar')).toBeNull();

    // Revisit Watch -> Remote, then verify STOP_PLAYBACK (idle) also clears watchContext
    click(byTestId(container, 'nav-tab-watch'));
    click(byTestId(container, 'nav-tab-remote'));
    expect(queryTestId(container, 'contextual-touchbar')).not.toBeNull();
    act(() => {
      eng.sendCommand({ type: 'STOP_PLAYBACK', txId: 199 });
    });
    expect(queryTestId(container, 'contextual-touchbar')).toBeNull();

    // Switch to Touchpad and simulate wheel scroll (0x01 scroll: true)
    click(byTestId(container, 'mode-touchpad-btn'));
    const pad = byTestId(container, 'touchpad-surface');
    act(() => {
      pad.dispatchEvent(new WheelEvent('wheel', { deltaX: 0, deltaY: 32, bubbles: true }));
    });
    expect(touchSpy).toHaveBeenCalledWith(
      expect.objectContaining({ scroll: true, dy: 32 })
    );

    // Toggle Live UI Preview (0x02) and verify drmMasked shield
    eng.setPreviewCapturer(() => new Uint8Array([0xff, 0xd8, 0xff, 0xd9]));
    click(byTestId(container, 'toggle-preview-btn'));

    await act(async () => {
      await eng.capturePreviewOnce();
    });
    expect(byTestId(container, 'preview-drawer')).toBeTruthy();
    // Restart channel playback to check drmProtected === true -> shield visible
    act(() => {
      eng.sendCommand({ type: 'PLAY_CHANNEL', txId: 201, channelId: 'ch_stb' });
    });
    await act(async () => {
      await eng.capturePreviewOnce();
    });
    expect(byTestId(container, 'drm-shield-overlay').textContent).toContain('DRM');

    // Stop playback -> drmProtected becomes false -> shield clears on next frame
    act(() => {
      eng.sendCommand({ type: 'STOP_PLAYBACK', txId: 202 });
    });
    await act(async () => {
      await eng.capturePreviewOnce();
    });
    expect(queryTestId(container, 'drm-shield-overlay')).toBeNull();
  });

  it('switches ru / uk / en locales cleanly across tabs, channel taxonomy chips, quick resume capsules, and touchbar', () => {
    mountApp();

    expect(byTestId(container, 'nav-tab-watch').textContent).toContain('Смотреть');
    expect(byTestId(container, 'channel-tab-g:cinema').textContent).toBe('Кино и сериалы');
    expect(byTestId(container, 'quick-resume-sweettv').textContent).toContain('ТВ-каналы');
    expect(byTestId(container, 'quick-resume-youtube').textContent).toContain('Главная');

    click(byTestId(container, 'nav-tab-settings'));
    click(byTestId(container, 'language-selector-trigger'));
    click(byTestId(container, 'lang-btn-uk'));
    expect(byTestId(container, 'nav-tab-watch').textContent).toContain('Дивитись');
    expect(byTestId(container, 'nav-tab-settings').textContent).toContain('Налаштування');

    // Even going directly to Remote tab shows Ukrainian touchbar labels
    click(byTestId(container, 'nav-tab-remote'));
    expect(byTestId(container, 'touchbar-section-label').textContent).toContain('ТБ-канали');
    click(byTestId(container, 'nav-tab-watch'));
    expect(byTestId(container, 'channel-tab-g:cinema').textContent).toBe('Кіно та серіали');
    expect(byTestId(container, 'channel-tab-all').textContent).toBe('Усі');
    expect(byTestId(container, 'quick-resume-sweettv').textContent).toContain('ТБ-канали');
    expect(byTestId(container, 'quick-resume-youtube').textContent).toContain('Головна');

    click(byTestId(container, 'nav-tab-settings'));
    click(byTestId(container, 'language-selector-trigger'));
    click(byTestId(container, 'lang-btn-en'));
    expect(byTestId(container, 'nav-tab-watch').textContent).toContain('Watch');
    expect(byTestId(container, 'nav-tab-settings').textContent).toContain('Settings');
    click(byTestId(container, 'nav-tab-watch'));
    expect(byTestId(container, 'channel-tab-g:cinema').textContent).toBe('Movies & Series');
    expect(byTestId(container, 'channel-tab-all').textContent).toBe('All');
    expect(byTestId(container, 'quick-resume-sweettv').textContent).toContain('TV Channels');
    expect(byTestId(container, 'quick-resume-youtube').textContent).toContain('Home');

    click(byTestId(container, 'nav-tab-settings'));
    click(byTestId(container, 'language-selector-trigger'));
    click(byTestId(container, 'lang-btn-ru'));
    expect(byTestId(container, 'nav-tab-watch').textContent).toContain('Смотреть');
  });

  it('validates YouTube Key Wizard and dispatches credentials to core without leaking them in events or logs', () => {
    const { sentCommands, receivedEvents } = mountApp();
    const logSpy = vi.spyOn(console, 'log').mockImplementation(() => {});

    click(byTestId(container, 'nav-tab-settings'));
    click(byTestId(container, 'start-yt-keys-btn'));

    const form = byTestId(container, 'yt-key-wizard-form') as HTMLFormElement;
    const keyInput = byTestId(container, 'yt-apikey-input') as HTMLInputElement;
    const clientInput = byTestId(container, 'yt-clientid-input') as HTMLInputElement;
    const secretInput = byTestId(container, 'yt-clientsecret-input') as HTMLInputElement;

    const fakeKey = 'AIzaSyFakeDemoKey12345678';
    const fakeClientId = '123456789-demoapp.apps.googleusercontent.com';
    const fakeSecret = 'GOCSPX-FakeDemoSecret98765';

    setInputValue(keyInput, fakeKey);
    setInputValue(clientInput, fakeClientId);
    setInputValue(secretInput, fakeSecret);

    act(() => {
      form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    });

    const onboardingCmds = sentCommands.filter(
      (c): c is Extract<ClientCommand, { type: 'ONBOARDING_ACTION' }> =>
        c.type === 'ONBOARDING_ACTION' && c.action === 'keys_validated'
    );
    expect(onboardingCmds).toHaveLength(1);
    expect(onboardingCmds[0].checks).toEqual({
      key: true,
      clientId: true,
      secret: true,
    });
    expect(onboardingCmds[0].credentials).toEqual({
      apiKey: fakeKey,
      clientId: fakeClientId,
      clientSecret: fakeSecret,
    });

    const serializedEvents = JSON.stringify(receivedEvents);
    expect(serializedEvents).not.toContain('AIza');
    expect(serializedEvents).not.toContain('GOCSPX');
    expect(logSpy).not.toHaveBeenCalled();

    // Inputs cleared immediately after dispatch
    expect(keyInput.value).toBe('');
    expect(clientInput.value).toBe('');
    expect(secretInput.value).toBe('');
    logSpy.mockRestore();
  });

  it('displays Cast banner with Return to TV and local EPG search timing on Watch tab', () => {
    const { engine: eng } = mountApp();

    act(() => {
      eng.sendCommand({
        type: 'MOCK_SIMULATE_CAST',
        owner: 'airplay',
      });
    });

    expect(byTestId(container, 'cast-banner').textContent).toContain('AirPlay');
    click(byTestId(container, 'cast-return-tv-btn'));
    expect(queryTestId(container, 'cast-banner')).toBeNull();

    // EPG search on Watch tab
    const searchInput = byTestId(container, 'epg-search-input') as HTMLInputElement;
    setInputValue(searchInput, 'МастерШеф');
    expect(byTestId(container, 'epg-search-timing').textContent).toContain('мс');
    expect(byTestId(container, 'epg-search-results').textContent).toContain('МастерШеф');
  });

  it('uses WELCOME channels without LOAD_CATALOG and caches tab catalogs across section & tab switches', () => {
    const { sentCommands } = mountApp();

    const loadCmds = () =>
      sentCommands.filter(
        (c): c is Extract<ClientCommand, { type: 'LOAD_CATALOG' }> =>
          c.type === 'LOAD_CATALOG'
      );

    // Initial Channels tab uses WELCOME channels with zero LOAD_CATALOG commands
    expect(byTestId(container, 'channel-list').textContent).toContain('СТБ HD');
    expect(loadCmds()).toHaveLength(0);

    // Switch Channels -> Movies -> Series -> Shows -> YouTube (1 LOAD_CATALOG per uncached tab)
    click(byTestId(container, 'sweettv-sec-movies'));
    expect(byTestId(container, 'sweettv-vod-grid').textContent).toContain('Дюна');
    expect(loadCmds()).toHaveLength(1);

    click(byTestId(container, 'sweettv-sec-series'));
    expect(byTestId(container, 'sweettv-vod-grid').textContent).toContain('Кріпосна');
    expect(loadCmds()).toHaveLength(2);

    click(byTestId(container, 'sweettv-sec-shows'));
    expect(byTestId(container, 'sweettv-vod-grid').textContent).toContain('Холостяк');
    expect(loadCmds()).toHaveLength(3);

    click(byTestId(container, 'source-youtube-btn'));
    expect(byTestId(container, 'yt-list').textContent).toContain('Карпати');
    expect(loadCmds()).toHaveLength(4);

    // Switch back across all cached tabs & Remote -> Watch: zero duplicate LOAD_CATALOG commands
    click(byTestId(container, 'source-sweettv-btn'));
    // Note: WatchTab stayed on 'shows' while switching source
    expect(byTestId(container, 'sweettv-vod-grid').textContent).toContain('Холостяк');
    click(byTestId(container, 'sweettv-sec-movies'));
    expect(byTestId(container, 'sweettv-vod-grid').textContent).toContain('Дюна');
    click(byTestId(container, 'sweettv-sec-series'));
    expect(byTestId(container, 'sweettv-vod-grid').textContent).toContain('Кріпосна');
    click(byTestId(container, 'sweettv-sec-channels'));
    expect(byTestId(container, 'channel-list').textContent).toContain('СТБ HD');

    // Bottom nav switch Watch -> Remote -> Watch -> Movies also keeps cache intact
    click(byTestId(container, 'nav-tab-remote'));
    click(byTestId(container, 'nav-tab-watch'));
    click(byTestId(container, 'sweettv-sec-movies'));
    expect(byTestId(container, 'sweettv-vod-grid').textContent).toContain('Дюна');
    click(byTestId(container, 'source-youtube-btn'));
    expect(byTestId(container, 'yt-list').textContent).toContain('Карпати');

    expect(loadCmds()).toHaveLength(4);
  });

  it('deduplicates image prefetches across PhoneRemoteApp tab switches', () => {
    const appLoads: string[] = [];
    const appImageCache = new PhoneImageCache({
      maxEntries: 128,
      loader: (url, onDone) => {
        appLoads.push(url);
        onDone(true);
      },
    });
    mountApp({
      baseHttpUrl: 'http://192.168.2.2:8080',
      imageCache: appImageCache,
    });

    click(byTestId(container, 'sweettv-sec-movies'));
    const countAfterMovies = appLoads.length;
    expect(countAfterMovies).toBeGreaterThan(0);

    click(byTestId(container, 'sweettv-sec-channels'));
    click(byTestId(container, 'sweettv-sec-movies'));
    expect(appLoads).toHaveLength(countAfterMovies);
  });

  it('hydrates unhydrated VOD/Series cards lazily via LOAD_VOD_DETAIL -> VOD_DETAIL', () => {
    const listeners = new Set<(e: CoreEvent) => void>();
    const sent: ClientCommand[] = [];
    const mockTransport: CoreTransport = {
      connect: () => {
        for (const l of listeners) {
          l({
            type: 'WELCOME',
            protocolVersion: 1,
            player: {
              serverTimeMs: 1_700_000_000_000,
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
            channels: [],
          });
        }
      },
      disconnect: () => {},
      getConnectionState: () => 'connected',
      onEvent: (cb) => {
        listeners.add(cb);
        return () => listeners.delete(cb);
      },
      onPreviewFrame: () => () => {},
      onConnectionState: () => () => {},
      sendTouchDelta: () => {},
      sendCommand: (cmd) => {
        sent.push(cmd);
        if (cmd.type === 'LOAD_CATALOG' && cmd.section === 'series') {
          for (const l of listeners) {
            l({
              type: 'CATALOG_SLICE',
              source: 'sweettv',
              section: 'series',
              items: [
                {
                  id: 'series_lazy_1',
                  kind: 'series',
                  title: 'Лінивий серіал',
                  posterUri: 'cache://poster/series_lazy_1',
                  // seasons & description intentionally omitted in summary slice
                },
              ],
              total: 1,
              offset: 0,
            });
          }
        }
      },
    };

    act(() => {
      root = createRoot(container);
      root.render(<PhoneRemoteApp transport={mockTransport} initialLocale="uk" />);
    });

    click(byTestId(container, 'sweettv-sec-series'));
    click(container.querySelector('[data-testid="vod-card-series_lazy_1"] .pr-media-card__btn')!);

    const detailCmds = sent.filter(
      (c): c is Extract<ClientCommand, { type: 'LOAD_VOD_DETAIL' }> =>
        c.type === 'LOAD_VOD_DETAIL'
    );
    expect(detailCmds).toHaveLength(1);
    expect(detailCmds[0]).toMatchObject({
      type: 'LOAD_VOD_DETAIL',
      appId: 'sweettv',
      itemId: 'series_lazy_1',
    });
    expect(byTestId(container, 'detail-loading')).toBeTruthy();

    // Deliver VOD_DETAIL and verify opened sheet updates immediately
    act(() => {
      for (const l of listeners) {
        l({
          type: 'VOD_DETAIL',
          txId: detailCmds[0].txId,
          appId: 'sweettv',
          item: {
            id: 'series_lazy_1',
            kind: 'series',
            title: 'Лінивий серіал',
            description: 'Повний опис серіалу після дозавантаження.',
            posterUri: 'cache://poster/series_lazy_1',
            seasons: [
              {
                number: 1,
                title: 'Сезон 1',
                episodes: [
                  {
                    id: 'ep_lazy_1',
                    number: 1,
                    title: 'Пілотна серія',
                    durationMs: 2_700_000,
                  },
                ],
              },
            ],
          },
        });
      }
    });

    expect(byTestId(container, 'detail-description').textContent).toContain(
      'Повний опис серіалу'
    );
    expect(byTestId(container, 'detail-episode-list').textContent).toContain(
      'Пілотна серія'
    );
  });

  it('emits SEND_TEXT from RemoteTab keyboard bar and WatchTab search inputs (debounced 250ms on draft, immediate on submit) while blocking secrets', () => {
    vi.useFakeTimers();
    const { sentCommands, receivedEvents } = mountApp();

    // WatchTab catalog search debounces draft SEND_TEXT (250ms) and sends submit: true immediately on Enter/submit
    click(byTestId(container, 'sweettv-sec-movies'));
    const catalogSearch = byTestId(container, 'sweettv-catalog-search') as HTMLInputElement;
    setInputValue(catalogSearch, 'Д');
    setInputValue(catalogSearch, 'Дю');
    setInputValue(catalogSearch, 'Дюна');
    // Before 250ms elapses, no draft SEND_TEXT was flooded
    expect(sentCommands.filter((c) => c.type === 'SEND_TEXT')).toHaveLength(0);
    act(() => {
      vi.advanceTimersByTime(260);
    });
    act(() => {
      catalogSearch.form?.dispatchEvent(
        new Event('submit', { bubbles: true, cancelable: true })
      );
    });

    // RemoteTab keyboard input bar emits SEND_TEXT and broadcasts TEXT_INPUT from MockCoreEngine
    click(byTestId(container, 'nav-tab-remote'));
    const remoteInput = byTestId(container, 'remote-text-input') as HTMLInputElement;
    setInputValue(remoteInput, 'Кайдаша');
    act(() => {
      byTestId(container, 'remote-text-form').dispatchEvent(
        new Event('submit', { bubbles: true, cancelable: true })
      );
    });

    const sendTextCmds = sentCommands.filter(
      (c): c is Extract<ClientCommand, { type: 'SEND_TEXT' }> =>
        c.type === 'SEND_TEXT'
    );
    expect(sendTextCmds).toEqual(
      expect.arrayContaining([
        expect.objectContaining({ type: 'SEND_TEXT', text: 'Дюна', submit: false }),
        expect.objectContaining({ type: 'SEND_TEXT', text: 'Дюна', submit: true }),
        expect.objectContaining({ type: 'SEND_TEXT', text: 'Кайдаша', submit: false }),
        expect.objectContaining({ type: 'SEND_TEXT', text: 'Кайдаша', submit: true }),
      ])
    );

    const textInputs = receivedEvents.filter(
      (e): e is Extract<CoreEvent, { type: 'TEXT_INPUT' }> =>
        e.type === 'TEXT_INPUT'
    );
    expect(textInputs).toEqual(
      expect.arrayContaining([
        expect.objectContaining({ type: 'TEXT_INPUT', text: 'Кайдаша', submit: true }),
      ])
    );

    // Secrets are blocked locally and never sent over transport
    const countBeforeSecret = sendTextCmds.length;
    setInputValue(remoteInput, 'AIzaSySecretKey123456789');
    const sendTextAfter = sentCommands.filter((c) => c.type === 'SEND_TEXT');
    expect(sendTextAfter).toHaveLength(countBeforeSecret);
    expect(byTestId(container, 'error-toast')).toBeTruthy();
  });

  it('invalidates cached YouTube tabs when activeYtProfileId or ytSignedIn changes in SYSTEM_STATE', () => {
    const listeners = new Set<(e: CoreEvent) => void>();
    const sent: ClientCommand[] = [];
    let currentProfile: string | null = 'prof_1';
    let ytSignedIn = false;

    const baseSystem = {
      lang: 'ru' as const,
      audioOut: 'hdmi' as const,
      cecState: 'on' as const,
      qualityCap: '1080p' as const,
      favourites: [],
      resumePositions: {},
      ytKeysConfigured: true,
      ytSignedIn,
      ytProfiles: [
        { id: 'prof_1', name: 'Personal' },
        { id: 'prof_2', name: 'Kids' },
      ],
      activeYtProfileId: currentProfile,
      ytHasChannel: 'yes' as const,
      sweettvSignedIn: true,
      deviceIp: '192.168.2.2',
      networkKind: 'wifi' as const,
    };

    const mockTransport: CoreTransport = {
      connect: () => {
        for (const l of listeners) {
          l({
            type: 'WELCOME',
            protocolVersion: 1,
            player: {
              serverTimeMs: 1_700_000_000_000,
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
            channels: [],
          });
          l({ type: 'SYSTEM_STATE', system: { ...baseSystem } });
        }
      },
      disconnect: () => {},
      getConnectionState: () => 'connected',
      onEvent: (cb) => {
        listeners.add(cb);
        return () => listeners.delete(cb);
      },
      onPreviewFrame: () => () => {},
      onConnectionState: () => () => {},
      sendTouchDelta: () => {},
      sendCommand: (cmd) => {
        sent.push(cmd);
        if (cmd.type === 'LOAD_CATALOG' && cmd.source === 'youtube') {
          const itemTitle =
            currentProfile === 'prof_2'
              ? 'Kids Video'
              : ytSignedIn
                ? 'Signed-In Video'
                : 'Guest Video';
          for (const l of listeners) {
            l({
              type: 'CATALOG_SLICE',
              source: 'youtube',
              section: cmd.section,
              items: [
                {
                  id: `yt_${currentProfile}_${ytSignedIn ? 'in' : 'out'}`,
                  kind: 'youtube_video',
                  title: itemTitle,
                  posterUri: 'cache://thumb/yt_test',
                },
              ],
              total: 1,
              offset: 0,
            });
          }
        }
      },
    };

    act(() => {
      root = createRoot(container);
      root.render(<PhoneRemoteApp transport={mockTransport} initialLocale="ru" />);
    });

    const ytLoadCount = () =>
      sent.filter((c) => c.type === 'LOAD_CATALOG' && c.source === 'youtube').length;

    // Initial load on YouTube
    click(byTestId(container, 'source-youtube-btn'));
    expect(byTestId(container, 'yt-list').textContent).toContain('Guest Video');
    expect(ytLoadCount()).toBe(1);

    // Cached when switching away & back without profile/auth change
    click(byTestId(container, 'source-sweettv-btn'));
    click(byTestId(container, 'source-youtube-btn'));
    expect(ytLoadCount()).toBe(1);

    // Change ytSignedIn via SYSTEM_STATE -> invalidates cache and re-fetches active YouTube tab
    ytSignedIn = true;
    act(() => {
      for (const l of listeners) {
        l({ type: 'SYSTEM_STATE', system: { ...baseSystem, ytSignedIn: true } });
      }
    });
    expect(byTestId(container, 'yt-list').textContent).toContain('Signed-In Video');
    expect(ytLoadCount()).toBe(2);

    // Switch to SWEET.TV, then change activeYtProfileId via SYSTEM_STATE -> invalidates cached YouTube tabs
    click(byTestId(container, 'source-sweettv-btn'));
    currentProfile = 'prof_2';
    act(() => {
      for (const l of listeners) {
        l({
          type: 'SYSTEM_STATE',
          system: { ...baseSystem, ytSignedIn: true, activeYtProfileId: 'prof_2' },
        });
      }
    });

    click(byTestId(container, 'source-youtube-btn'));
    expect(byTestId(container, 'yt-list').textContent).toContain('Kids Video');
    expect(ytLoadCount()).toBe(3);
  });

  it('does not render stale previous-filter or previous-locale catalog items while LOAD_CATALOG is in flight', () => {
    vi.useFakeTimers();
    const { engine: eng, sentCommands } = mountApp({ latencyMs: 120 });

    // Load Movies (filter: all, locale: ru)
    click(byTestId(container, 'sweettv-sec-movies'));
    expect(byTestId(container, 'catalog-loading')).toBeTruthy();

    act(() => {
      vi.advanceTimersByTime(150);
    });
    expect(byTestId(container, 'sweettv-vod-grid').textContent).toContain('Дюна: Частина друга');

    // Switch filter to 'drama' -> while LOAD_CATALOG is in flight, stale 'all' item (inception / scifi-only) must NOT render
    click(byTestId(container, 'genre-chip-action'));
    expect(byTestId(container, 'catalog-loading')).toBeTruthy();
    expect(byTestId(container, 'sweettv-vod-grid').textContent).not.toContain('Дюна: Частина друга');

    act(() => {
      vi.advanceTimersByTime(150);
    });
    expect(byTestId(container, 'sweettv-vod-grid').textContent).toContain('Довбуш');

    // Switch locale via Settings -> return to Movies while locale 'uk' LOAD_CATALOG is in flight
    click(byTestId(container, 'nav-tab-settings'));
    click(byTestId(container, 'language-selector-trigger'));
    click(byTestId(container, 'lang-btn-uk'));
    // Note: flush SET_SYSTEM_PREF latency
    act(() => {
      vi.advanceTimersByTime(150);
    });

    click(byTestId(container, 'nav-tab-watch'));
    click(byTestId(container, 'sweettv-sec-movies'));
    // Re-entering Movies defaults filter to 'all' under locale 'uk' -> must show loading, not stale 'ru'/'action' items
    expect(byTestId(container, 'catalog-loading')).toBeTruthy();
    expect(byTestId(container, 'sweettv-vod-grid').textContent).not.toContain('Довбуш');

    act(() => {
      vi.advanceTimersByTime(150);
    });
    expect(byTestId(container, 'sweettv-vod-grid').textContent).toContain('Дюна: Частина друга');
    expect(
      sentCommands.filter((c) => c.type === 'LOAD_CATALOG' && c.section === 'movies').length
    ).toBeGreaterThanOrEqual(3);
    void eng;
  });

  it('renders Settings without Web Apps, displays status rows and TV Power, and supports 28-language selector with coreLocale sync', () => {
    const { engine: eng, sentCommands } = mountApp();

    click(byTestId(container, 'nav-tab-settings'));
    const settingsTab = byTestId(container, 'settings-tab');

    // Web Apps section is completely omitted from Settings
    expect(queryTestId(settingsTab, 'launch-webapp-netflix')).toBeNull();
    expect(queryTestId(settingsTab, 'launch-webapp-disney')).toBeNull();
    expect(queryTestId(settingsTab, 'launch-webapp-prime')).toBeNull();
    expect(queryTestId(settingsTab, 'launch-webapp-max')).toBeNull();
    expect(settingsTab.textContent).not.toContain('Web Apps');
    expect(settingsTab.textContent).not.toContain('Веб-приложения');

    // Connected Accounts status rows
    const sweetCard = byTestId(settingsTab, 'status-card-sweettv');
    const ytCard = byTestId(settingsTab, 'status-card-youtube');
    const keysCard = byTestId(settingsTab, 'status-card-yt-keys');
    expect(sweetCard.querySelector('.pr-status-dot')).toBeTruthy();
    expect(ytCard.querySelector('.pr-status-dot')).toBeTruthy();
    expect(keysCard.querySelector('.pr-status-dot')).toBeTruthy();
    expect(byTestId(sweetCard, 'start-sweettv-signin-btn')).toBeTruthy();
    expect(byTestId(ytCard, 'start-yt-signin-btn')).toBeTruthy();
    expect(byTestId(keysCard, 'start-yt-keys-btn')).toBeTruthy();

    // TV Power (CEC) state badge + Wake / Standby buttons
    expect(byTestId(settingsTab, 'cec-state-badge')).toBeTruthy();
    click(byTestId(settingsTab, 'cec-standby-btn'));
    click(byTestId(settingsTab, 'cec-wake-btn'));
    const cecCmds = sentCommands.filter(
      (c): c is Extract<ClientCommand, { type: 'CEC_CONTROL' }> =>
        c.type === 'CEC_CONTROL'
    );
    expect(cecCmds.map((c) => c.action)).toEqual(['standby', 'wake']);

    // Scalable 28-language selector
    const langSection = byTestId(settingsTab, 'language-selector');
    const trigger = byTestId(langSection, 'language-selector-trigger');
    expect(queryTestId(langSection, 'language-picker-list')).toBeNull();

    click(trigger);
    const list = byTestId(langSection, 'language-picker-list');
    const options = list.querySelectorAll('[data-testid^="lang-btn-"]');
    expect(options.length).toBeGreaterThanOrEqual(25);
    expect(options.length).toBe(28);

    // Search narrows language list and keeps matching non-core language selectable
    const searchInput = byTestId(langSection, 'language-search-input') as HTMLInputElement;
    setInputValue(searchInput, 'Polski');
    expect(list.querySelectorAll('[data-testid^="lang-btn-"]')).toHaveLength(1);

    click(byTestId(langSection, 'lang-btn-pl'));
    // Closes drawer, sends coreLocale: 'en', keeps 'Polski' selected even after SYSTEM_STATE echo
    expect(queryTestId(langSection, 'language-picker-list')).toBeNull();
    expect(trigger.textContent).toContain('Polski');
    const prefCmds = sentCommands.filter(
      (c): c is Extract<ClientCommand, { type: 'SET_SYSTEM_PREF' }> =>
        c.type === 'SET_SYSTEM_PREF' && c.lang !== undefined
    );
    expect(prefCmds[prefCmds.length - 1]?.lang).toBe('en');

    // External SYSTEM_STATE switching to 'uk' propagates to selectedLanguageId
    act(() => {
      eng.sendCommand({ type: 'SET_SYSTEM_PREF', txId: 500, lang: 'uk' });
    });
    expect(trigger.textContent).toContain('Українська');
  });

  it('uses compact single-row horizontal scroll bars on WatchTab and stacked grid touchbar on RemoteTab', () => {
    mountApp();

    const watchTab = byTestId(container, 'watch-tab');
    const sweetSecGrid = byTestId(watchTab, 'sweettv-section-grid');
    expect(sweetSecGrid.className).toContain('pr-tab-grid--scroll');
    expect(sweetSecGrid.querySelectorAll('button')).toHaveLength(6);

    const channelTabsGrid = byTestId(watchTab, 'channel-tabs-grid');
    expect(channelTabsGrid.className).toContain('pr-chip-grid--scroll');
    expect(watchTab.querySelectorAll('.pr-chip-row')).toHaveLength(0);

    // Channel rows display logo, number & title, current programme info, archive badge, fav toggle, and EPG button
    const firstChannelRow = byTestId(watchTab, 'channel-row-ch_stb');
    expect(firstChannelRow.querySelector('.pr-channel-row__logo')).toBeTruthy();
    expect(firstChannelRow.querySelector('.pr-channel-row__title')?.textContent).toContain('СТБ HD');
    expect(firstChannelRow.querySelector('.pr-channel-row__prog')?.textContent?.trim().length).toBeGreaterThan(0);
    expect(firstChannelRow.querySelector('.pr-channel-row__sub')?.textContent).toContain('168h');
    expect(firstChannelRow.querySelector('[data-testid="fav-ch-ch_stb"] svg')).toBeTruthy();
    expect(firstChannelRow.querySelector('[data-testid="open-guide-ch_stb"] svg')).toBeTruthy();

    // Switch to YouTube -> single-row horizontal scroll sections and kind filter bars
    click(byTestId(watchTab, 'source-youtube-btn'));
    const ytSecGrid = byTestId(watchTab, 'yt-section-grid');
    expect(ytSecGrid.className).toContain('pr-tab-grid--scroll');
    expect(ytSecGrid.querySelectorAll('button')).toHaveLength(7);
    expect(byTestId(watchTab, 'yt-kind-grid').className).toContain('pr-chip-grid--scroll');
    expect(watchTab.querySelectorAll('.pr-chip-row')).toHaveLength(0);

    // Switch to Remote -> touchbar has header row + wrapped chip grid below
    click(byTestId(container, 'nav-tab-remote'));
    const touchbar = byTestId(container, 'contextual-touchbar');
    expect(touchbar.querySelector('.pr-touchbar__head')).toBeTruthy();
    const touchbarGrid = byTestId(touchbar, 'touchbar-chips-grid');
    expect(touchbarGrid.className).toContain('pr-touchbar__chips--grid');
    expect(touchbarGrid.querySelectorAll('button').length).toBeGreaterThan(0);
  });

  it('TC-11 & TC-15: drops out-of-order CATALOG_SLICE and silently revalidates on WS reconnect', () => {
    // Custom transport to control out-of-order responses and reconnect state transitions
    const sent: ClientCommand[] = [];
    const eventListeners = new Set<(e: CoreEvent) => void>();
    const connListeners = new Set<(s: 'connecting' | 'connected' | 'reconnecting' | 'disconnected') => void>();
    let connState: 'connecting' | 'connected' | 'reconnecting' | 'disconnected' = 'connected';

    const customTransport: CoreTransport = {
      connect: () => {},
      disconnect: () => {},
      sendCommand: (cmd) => {
        sent.push(cmd);
      },
      sendTouchDelta: () => {},
      onEvent: (cb) => {
        eventListeners.add(cb);
        return () => eventListeners.delete(cb);
      },
      onPreviewFrame: () => () => {},
      onConnectionState: (cb) => {
        connListeners.add(cb);
        return () => connListeners.delete(cb);
      },
      getConnectionState: () => connState,
    };

    const emit = (ev: CoreEvent) => {
      act(() => {
        for (const l of eventListeners) l(ev);
      });
    };
    const setConn = (s: typeof connState) => {
      connState = s;
      act(() => {
        for (const l of connListeners) l(s);
      });
    };

    act(() => {
      root = createRoot(container);
      root.render(<PhoneRemoteApp transport={customTransport} initialLocale="ru" />);
    });

    // Switch to Movies -> fires req1 (filter: 'all')
    click(byTestId(container, 'sweettv-sec-movies'));
    const req1 = sent.find(
      (c): c is Extract<ClientCommand, { type: 'LOAD_CATALOG' }> =>
        c.type === 'LOAD_CATALOG' && c.section === 'movies'
    )!;
    expect(req1.requestId).toBeDefined();

    // Deliver req1 with genres so we can switch genre chip to 'drama'
    emit({
      type: 'CATALOG_SLICE',
      source: 'sweettv',
      section: 'movies',
      requestId: req1.requestId,
      filter: 'all',
      sort: 'popular',
      query: '',
      total: 1,
      offset: 0,
      genres: [
        { id: 'all', label: 'Все' },
        { id: 'drama', label: 'Драма' },
        { id: 'comedy', label: 'Комедия' },
      ],
      items: [{ id: 'm_all', kind: 'movie', title: 'All Movie', posterUri: 'cache://p/1' }],
    });

    // Click 'drama' (req2) then immediately 'comedy' (req3)
    click(byTestId(container, 'genre-chip-drama'));
    click(byTestId(container, 'genre-chip-comedy'));
    const loads = sent.filter(
      (c): c is Extract<ClientCommand, { type: 'LOAD_CATALOG' }> =>
        c.type === 'LOAD_CATALOG' && c.section === 'movies'
    );
    const reqDrama = loads.find((l) => l.filter === 'drama')!;
    const reqComedy = loads.find((l) => l.filter === 'comedy')!;
    expect(reqComedy.requestId!).toBeGreaterThan(reqDrama.requestId!);

    // Comedy arrives FIRST
    emit({
      type: 'CATALOG_SLICE',
      source: 'sweettv',
      section: 'movies',
      requestId: reqComedy.requestId,
      filter: 'comedy',
      sort: 'popular',
      query: '',
      total: 1,
      offset: 0,
      items: [{ id: 'm_com', kind: 'movie', title: 'Comedy Hit', posterUri: 'cache://p/com' }],
    });
    expect(container.textContent).toContain('Comedy Hit');

    // Stale Drama arrives LATE -> MUST NOT overwrite visible Comedy grid
    emit({
      type: 'CATALOG_SLICE',
      source: 'sweettv',
      section: 'movies',
      requestId: reqDrama.requestId,
      filter: 'drama',
      sort: 'popular',
      query: '',
      total: 1,
      offset: 0,
      items: [{ id: 'm_drm', kind: 'movie', title: 'Drama Film', posterUri: 'cache://p/drm' }],
    });
    expect(container.textContent).toContain('Comedy Hit');
    expect(container.textContent).not.toContain('Drama Film');

    // TC-15: WS reconnect (reconnecting -> connected) silently revalidates active view without clearing visible items
    const loadCountBeforeReconnect = sent.filter((c) => c.type === 'LOAD_CATALOG').length;
    setConn('reconnecting');
    setConn('connected');
    expect(container.textContent).toContain('Comedy Hit');
    const loadCountAfterReconnect = sent.filter((c) => c.type === 'LOAD_CATALOG').length;
    expect(loadCountAfterReconnect).toBeGreaterThan(loadCountBeforeReconnect);
  });

  it('applies Zephyr Spatial Frosted-Glass 390x844 daylight palette, >=44px tap targets, compact chrome, zero DEMO badges, frosted touchpad/OK pill, and timeshift controls', async () => {
    const { engine: eng, sentCommands } = mountApp();

    // 1. Zephyr Spatial Frosted-Glass daylight root CSS variables
    const rootEl = byTestId(container, 'phone-remote-app');
    expect(rootEl.style.getPropertyValue('--pr-bg').toLowerCase()).toBe('#f9f9ff');
    expect(rootEl.style.getPropertyValue('--pr-bg-deep').toLowerCase()).toBe('#ebedf8');
    expect(rootEl.style.getPropertyValue('--pr-card')).toBe('rgba(255, 255, 255, 0.549)');
    expect(rootEl.style.getPropertyValue('--pr-accent').toLowerCase()).toBe('#005ab3');
    expect(rootEl.style.getPropertyValue('--pr-text').toLowerCase()).toBe('#181c23');
    expect(rootEl.querySelector('.pr-backdrop-wash')).toBeTruthy();

    // Zero DEMO badges anywhere in PhoneRemoteApp
    expect(container.textContent).not.toMatch(/\bDEMO\b/);

    // 2. Compact top chrome: frosted status pill + >=44px Mute, Keyboard, Power actions
    const header = byTestId(container, 'pr-header');
    expect(byTestId(header, 'header-status-pill')).toBeTruthy();
    const muteBtn = byTestId(header, 'header-mute-btn');
    const keyboardBtn = byTestId(header, 'header-keyboard-btn');
    const powerBtn = byTestId(header, 'header-power-btn');

    const volBefore = sentCommands.filter((c) => c.type === 'SET_VOLUME').length;
    click(muteBtn);
    expect(sentCommands.filter((c) => c.type === 'SET_VOLUME')).toHaveLength(volBefore + 1);

    const cecBefore = sentCommands.filter((c) => c.type === 'CEC_CONTROL').length;
    click(powerBtn);
    expect(sentCommands.filter((c) => c.type === 'CEC_CONTROL')).toHaveLength(cecBefore + 1);

    // Watch tab renders compact 2-row app & quick-resume bar
    const watchQuickBar = byTestId(container, 'watch-quick-bar');
    expect(watchQuickBar.querySelector('[data-testid="source-sweettv-btn"]')).toBeTruthy();
    expect(watchQuickBar.querySelector('[data-testid="watch-quick-resume-row"]')).toBeTruthy();

    // Header keyboard button jumps directly to Remote tab
    click(keyboardBtn);
    const remoteTab = byTestId(container, 'remote-tab');

    // 3. Remote tab: compact 2-row channel/app quick bar + frosted squircle D-pad with OK pill + touchpad toggle + tactile media controls
    const remoteQuickBar = byTestId(remoteTab, 'remote-quick-bar');
    expect(byTestId(remoteQuickBar, 'remote-quick-apps').querySelectorAll('button')).toHaveLength(3);
    const quickChannelBtns = byTestId(remoteQuickBar, 'remote-quick-channels').querySelectorAll('button');
    expect(quickChannelBtns.length).toBeGreaterThan(0);
    expect(quickChannelBtns.length).toBeLessThanOrEqual(4);

    const dpad = byTestId(remoteTab, 'svg-dpad');
    expect(dpad.className).toContain('pr-dpad--squircle');
    const okPill = byTestId(dpad, 'dpad-ok');
    click(okPill);
    expect(
      sentCommands.some((c) => c.type === 'KEY_INPUT' && c.key === 'OK')
    ).toBe(true);

    // Toggle to frosted capacitive touchpad surface and back
    click(byTestId(remoteTab, 'mode-touchpad-btn'));
    expect(byTestId(remoteTab, 'touchpad-surface')).toBeTruthy();
    click(byTestId(remoteTab, 'mode-dpad-btn'));
    expect(byTestId(remoteTab, 'svg-dpad')).toBeTruthy();

    // Tapping a quick channel pill dispatches PLAY_CHANNEL
    const playBefore = sentCommands.filter((c) => c.type === 'PLAY_CHANNEL').length;
    click(quickChannelBtns[0]);
    expect(sentCommands.filter((c) => c.type === 'PLAY_CHANNEL')).toHaveLength(playBefore + 1);

    // Tactile Play/Pause button on Remote tab dispatches SET_PAUSED
    const mediaControls = byTestId(remoteTab, 'remote-media-controls');
    expect(mediaControls.querySelectorAll('button')).toHaveLength(4);
    const pauseBefore = sentCommands.filter((c) => c.type === 'SET_PAUSED').length;
    click(byTestId(mediaControls, 'remote-play-pause'));
    expect(sentCommands.filter((c) => c.type === 'SET_PAUSED')).toHaveLength(pauseBefore + 1);

    // 4. Timeshift controls in NowPlayingSheet (-15s, +15s, From start, Go Live, 2x speed, scrubber)
    click(byTestId(container, 'compact-nowbar'));
    const sheet = byTestId(container, 'now-playing-sheet');
    expect(byTestId(sheet, 'seek-back-btn')).toBeTruthy();
    expect(byTestId(sheet, 'seek-fwd-btn')).toBeTruthy();
    expect(byTestId(sheet, 'from-start-btn')).toBeTruthy();
    expect(byTestId(sheet, 'go-live-btn')).toBeTruthy();
    expect(byTestId(sheet, 'speed-btn-2')).toBeTruthy();
    expect(byTestId(sheet, 'scrubber-rail')).toBeTruthy();
    click(byTestId(sheet, 'player-close-btn'));

    // Idle header swaps status pill for Living Room · Zephyr device pill (zero DEMO badges)
    act(() => {
      eng.sendCommand({ type: 'STOP_PLAYBACK', txId: 888 });
    });
    expect(byTestId(container, 'header-device-pill').textContent).toContain('Living Room · Zephyr');
    expect(container.textContent).not.toMatch(/\bDEMO\b/);

    // 5. Verify styles.css enforces daylight frosted-glass tokens, >=44px tap targets, zero retired dark/neon remnants, and compact single-row scrollers
    const fs = await import('node:fs');
    const path = await import('node:path');
    const cssText = fs.readFileSync(
      path.resolve(__dirname, '../src/styles.css'),
      'utf8'
    );
    expect(cssText).toMatch(/--pr-bg:\s*#f9f9ff;/i);
    expect(cssText).toMatch(/backdrop-filter:\s*blur\(24px\);/);
    expect(cssText).not.toMatch(/#0e1117/i);
    expect(cssText).not.toMatch(/#00d2c6/i);
    expect(cssText).not.toMatch(/0,\s*210,\s*198/);
    expect(cssText).toMatch(/\.pr-header__icon-btn[\s\S]*?min-width:\s*44px;[\s\S]*?min-height:\s*44px;/);
    expect(cssText).toMatch(/\.pr-dpad__btn[\s\S]*?min-width:\s*44px;[\s\S]*?min-height:\s*44px;/);
    expect(cssText).toMatch(/\.pr-dpad__ok[\s\S]*?min-width:\s*48px;[\s\S]*?min-height:\s*48px;/);
    expect(cssText).toMatch(/\.pr-tab-grid--scroll[\s\S]*?flex-wrap:\s*nowrap;[\s\S]*?overflow-x:\s*auto;[\s\S]*?scrollbar-width:\s*none;/);
    expect(cssText).toMatch(/\.pr-chip-grid--scroll[\s\S]*?flex-wrap:\s*nowrap;[\s\S]*?overflow-x:\s*auto;[\s\S]*?scrollbar-width:\s*none;/);
    expect(cssText).toMatch(/\.pr-tab-grid--scroll\s+\.pr-chip[\s\S]*?height:\s*32px;/);
    expect(cssText).toMatch(/\.pr-chip-grid--scroll\s+\.pr-chip[\s\S]*?height:\s*28px;/);
    expect(cssText).toMatch(/\.pr-source-btn[\s\S]*?height:\s*34px;/);
    expect(cssText).toMatch(/\.pr-browse\s+\.pr-input[\s\S]*?height:\s*34px;/);
  });

  it('Wave 2: enforces zero Unicode icon hacks, vector SVGs across all tabs, hidden idle status pill, real QR in onboarding, and flat grouped Settings rows', async () => {
    const fs = await import('node:fs');
    const path = await import('node:path');

    // 1. Static scan across all phone-remote source files for banned Unicode icon hacks
    const srcRoot = path.resolve(__dirname, '../src');
    const collectFiles = (dir: string): string[] => {
      const out: string[] = [];
      for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
        const full = path.join(dir, entry.name);
        if (entry.isDirectory()) out.push(...collectFiles(full));
        else if (/\.(ts|tsx)$/.test(entry.name)) out.push(full);
      }
      return out;
    };
    const bannedIcons = /[▶⏸⏮⏭⚙⌂📺★☆↵🎛☰ⓘ▲▼◀▴▾↺✕🔒✓○●←]/;
    for (const file of collectFiles(srcRoot)) {
      const content = fs.readFileSync(file, 'utf8');
      expect(content, `Banned Unicode icon found in ${path.basename(file)}`).not.toMatch(bannedIcons);
    }

    // 2. Runtime verification: vector SVGs in BottomNav, WatchTab, RemoteTab, NowPlaying, Settings
    const { engine: eng } = mountApp();

    // BottomNav renders SVG icons
    expect(byTestId(container, 'nav-tab-watch').querySelector('svg')).toBeTruthy();
    expect(byTestId(container, 'nav-tab-remote').querySelector('svg')).toBeTruthy();
    expect(byTestId(container, 'nav-tab-settings').querySelector('svg')).toBeTruthy();

    // Idle status pill is hidden when player transitions to idle (KILL-3)
    expect(queryTestId(container, 'header-status-pill')).not.toBeNull();
    act(() => {
      eng.sendCommand({ type: 'STOP_PLAYBACK', txId: 777 });
    });
    expect(queryTestId(container, 'header-status-pill')).toBeNull();

    // RemoteTab D-pad, keys, send button, and play/pause all render SVG icons
    click(byTestId(container, 'nav-tab-remote'));
    expect(byTestId(container, 'dpad-up').querySelector('svg')).toBeTruthy();
    expect(byTestId(container, 'dpad-down').querySelector('svg')).toBeTruthy();
    expect(byTestId(container, 'dpad-left').querySelector('svg')).toBeTruthy();
    expect(byTestId(container, 'dpad-right').querySelector('svg')).toBeTruthy();
    expect(byTestId(container, 'remote-text-submit').querySelector('svg')).toBeTruthy();
    expect(byTestId(container, 'remote-key-back').querySelector('svg')).toBeTruthy();
    expect(byTestId(container, 'remote-key-home').querySelector('svg')).toBeTruthy();
    expect(byTestId(container, 'remote-key-menu').querySelector('svg')).toBeTruthy();
    expect(byTestId(container, 'remote-key-info').querySelector('svg')).toBeTruthy();
    expect(byTestId(container, 'remote-play-pause').querySelector('svg')).toBeTruthy();

    // SettingsTab uses flat iOS/M3 grouped rows (zero nested .pr-status-card inside .pr-card-section)
    click(byTestId(container, 'nav-tab-settings'));
    const settings = byTestId(container, 'settings-tab');
    expect(settings.querySelectorAll('.pr-settings-group').length).toBeGreaterThanOrEqual(4);
    expect(settings.querySelectorAll('.pr-settings-row').length).toBeGreaterThanOrEqual(7);
    expect(settings.querySelectorAll('.pr-status-card')).toHaveLength(0);

    // Starting SWEET.TV sign-in onboarding renders a real scannable QR SVG
    click(byTestId(settings, 'start-sweettv-signin-btn'));
    const obSheet = byTestId(settings, 'ob-sheet');
    const qrSvg = obSheet.querySelector('[data-testid="qr-code-svg"] svg');
    expect(qrSvg).toBeTruthy();
    expect(qrSvg?.querySelector('path')).toBeTruthy();
  });

  it('defaults Phone Remote transport to same-origin ws/wss when ?host= is omitted and supports ?mock=1', () => {
    const httpCfg = resolvePhoneRemoteLocation('', {
      host: '192.168.1.50:8080',
      protocol: 'http:',
    });
    expect(httpCfg.demo).toBe(false);
    expect(httpCfg.host).toBe('192.168.1.50:8080');
    expect(httpCfg.baseHttpUrl).toBe('http://192.168.1.50:8080');

    const openedUrls: string[] = [];
    class FakeWs {
      readyState = 0;
      onopen: ((ev: unknown) => void) | null = null;
      onclose: ((ev: { code?: number; reason?: string }) => void) | null = null;
      onerror: ((ev: unknown) => void) | null = null;
      onmessage: ((ev: { data: unknown }) => void) | null = null;
      constructor(url: string) {
        openedUrls.push(url);
      }
      send(): void {}
      close(): void {}
    }

    const wsHttp = createTransport({
      host: httpCfg.host,
      demo: httpCfg.demo,
      locationProtocol: httpCfg.locationProtocol,
      WebSocketImpl: FakeWs,
    });
    expect(wsHttp).toBeInstanceOf(WebSocketTransport);
    wsHttp.connect();
    expect(openedUrls[0]).toBe('ws://192.168.1.50:8080/ws');
    wsHttp.disconnect();

    const httpsCfg = resolvePhoneRemoteLocation('', {
      host: 'zephyr.local',
      protocol: 'https:',
    });
    expect(httpsCfg.demo).toBe(false);
    expect(httpsCfg.baseHttpUrl).toBe('https://zephyr.local');
    const wsHttps = createTransport({
      host: httpsCfg.host,
      demo: httpsCfg.demo,
      locationProtocol: httpsCfg.locationProtocol,
      WebSocketImpl: FakeWs,
    });
    expect(wsHttps).toBeInstanceOf(WebSocketTransport);
    wsHttps.connect();
    expect(openedUrls[1]).toBe('wss://zephyr.local/ws');
    wsHttps.disconnect();

    const mockCfg = resolvePhoneRemoteLocation('?mock=1', {
      host: '192.168.1.50:8080',
      protocol: 'http:',
    });
    expect(mockCfg.demo).toBe(true);
    expect(mockCfg.baseHttpUrl).toBeUndefined();
    const mockTransport = createTransport({
      host: mockCfg.host,
      demo: mockCfg.demo,
      autoStartTimers: false,
    });
    expect(mockTransport).toBeInstanceOf(MockCoreEngine);

    const demoCfg = resolvePhoneRemoteLocation('?demo=1', {
      host: '192.168.1.50:8080',
      protocol: 'http:',
    });
    expect(demoCfg.demo).toBe(true);
  });
});
