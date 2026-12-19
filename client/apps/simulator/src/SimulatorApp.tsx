import React, { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import {
  DEFAULT_LOCALE,
  t,
  type CastStateSnapshot,
  type ClientCommand,
  type CoreEvent,
  type CoreTransport,
  type LocaleCode,
  type PlayerSnapshot,
  type SystemStateSnapshot,
  type TransportConnectionState,
} from '@tvos/protocol';
import {
  MockCoreEngine,
  createTransport,
  parseTransportOptions,
} from '@tvos/mock-core';
import { mountTvApp, type MountedTvApp } from '@tvos/reconciler';
import { CanvasHostBridge } from '@tvos/reconciler/canvas';
import { TvShellApp } from '@tvos/tv-shell';
import { PhoneRemoteApp } from '@tvos/phone-remote';
import {
  buildViewHref,
  mapKeyboardEventToCommand,
  parseSimulatorView,
  type SimulatorViewMode,
} from './keyboard.js';

export interface SimulatorAppProps {
  search?: string;
  pathname?: string;
  transport?: CoreTransport;
  initialView?: SimulatorViewMode;
  onBridgeReady?: (ctx: {
    transport: CoreTransport;
    canvasBridge: CanvasHostBridge;
  }) => void;
}

function isMockCoreEngine(transport: CoreTransport): transport is MockCoreEngine {
  return (
    transport instanceof MockCoreEngine ||
    (typeof (transport as MockCoreEngine).onKeyInput === 'function' &&
      typeof (transport as MockCoreEngine).setPreviewCapturer === 'function' &&
      typeof (transport as MockCoreEngine).onPointerState === 'function')
  );
}

function createInitialPlayer(): PlayerSnapshot {
  return {
    serverTimeMs: 0,
    lastAckTxId: 0,
    mode: 'idle',
    channelId: null,
    contentId: null,
    paused: false,
    speed: 1,
    positionMs: 0,
    bufferedAheadMs: 0,
    window: { minSeekMs: 0, maxSeekMs: 0, seekable: false },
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
}

function deriveBaseHttpUrl(host: string | undefined, locationProtocol: string): string | undefined {
  if (!host) return undefined;
  const clean = host
    .trim()
    .replace(/^wss?:\/\//i, '')
    .replace(/^https?:\/\//i, '')
    .replace(/\/+$/, '');
  if (!clean) return undefined;
  const scheme = locationProtocol === 'https:' ? 'https' : 'http';
  return `${scheme}://${clean}`;
}

export const SimulatorApp: React.FC<SimulatorAppProps> = ({
  search,
  pathname,
  transport: providedTransport,
  initialView,
  onBridgeReady,
}) => {
  const activeSearch =
    search ?? (typeof window !== 'undefined' ? window.location.search : '?demo=1');
  const activePathname =
    pathname ?? (typeof window !== 'undefined' ? window.location.pathname : '/');
  const locationProto =
    typeof window !== 'undefined' ? window.location.protocol : 'http:';

  const parsedOptions = useMemo(
    () => parseTransportOptions(activeSearch),
    [activeSearch]
  );
  const viewMode = useMemo(
    () => initialView ?? parseSimulatorView(activePathname, activeSearch),
    [initialView, activePathname, activeSearch]
  );

  const isDemo = parsedOptions.demo || !parsedOptions.host;
  const baseHttpUrl = useMemo(
    () => (isDemo ? undefined : deriveBaseHttpUrl(parsedOptions.host, locationProto)),
    [isDemo, parsedOptions.host, locationProto]
  );

  const transport = useMemo<CoreTransport>(() => {
    if (providedTransport) {
      return providedTransport;
    }
    return createTransport({
      host: parsedOptions.host,
      demo: parsedOptions.demo,
      initialLang: parsedOptions.lang,
      latencyMs: parsedOptions.latencyMs,
    });
  }, [
    providedTransport,
    parsedOptions.host,
    parsedOptions.demo,
    parsedOptions.lang,
    parsedOptions.latencyMs,
  ]);

  const txCounterRef = useRef(9000);
  const nextTxId = useCallback(() => {
    txCounterRef.current += 1;
    return txCounterRef.current;
  }, []);

  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const [connectionState, setConnectionState] = useState<TransportConnectionState>(() =>
    transport.getConnectionState()
  );
  const [player, setPlayer] = useState<PlayerSnapshot>(() => createInitialPlayer());
  const [cast, setCast] = useState<CastStateSnapshot>({ owner: 'shell', sinceMs: 0 });
  const [locale, setLocale] = useState<LocaleCode>(parsedOptions.lang ?? DEFAULT_LOCALE);
  const [latencyMs, setLatencyMs] = useState<number>(parsedOptions.latencyMs ?? 60);
  const [faultArmed, setFaultArmed] = useState<boolean>(false);

  const handleCoreEventForToolbar = useCallback((event: CoreEvent) => {
    switch (event.type) {
      case 'WELCOME':
        setPlayer(event.player);
        break;
      case 'PLAYER_STATE':
        setPlayer(event.player);
        break;
      case 'CAST_STATE':
        setCast(event.cast);
        break;
      case 'SYSTEM_STATE':
        setLocale(event.system.lang);
        break;
      case 'COMMAND_ERROR':
        setFaultArmed(false);
        break;
      default:
        break;
    }
  }, []);

  // Mount CanvasHostBridge + TvShellApp synchronously before child useEffects call transport.connect()
  useLayoutEffect(() => {
    const canvasBridge = new CanvasHostBridge({
      cacheBaseUrl: baseHttpUrl,
      onCommand: (cmd: ClientCommand) => {
        transport.sendCommand(cmd);
      },
    });

    if (canvasRef.current) {
      canvasBridge.attachCanvas(canvasRef.current);
    }

    const unsubEvent = transport.onEvent((event) => {
      canvasBridge.emitEvent(event);
      handleCoreEventForToolbar(event);
    });

    let unsubKey: (() => void) | null = null;
    let unsubPointer: (() => void) | null = null;
    const isMock = isMockCoreEngine(transport);

    if (isMock) {
      unsubKey = transport.onKeyInput((keyEvent) => {
        canvasBridge.emitEvent(keyEvent);
      });
      transport.setPreviewCapturer(() => canvasBridge.capturePreviewJpeg(0.72));
      unsubPointer = transport.onPointerState((ptr) => {
        canvasBridge.setCursorOverlay({
          x: ptr.x,
          y: ptr.y,
          visible: ptr.visible,
          pressed: ptr.lastTapMs > 0 && Date.now() - ptr.lastTapMs < 180,
        });
      });
    }

    const mountedApp: MountedTvApp = mountTvApp(
      <TvShellApp bridge={canvasBridge} initialLocale={parsedOptions.lang} />,
      canvasBridge
    );

    // If transport was already connected before mount (e.g., unit test harness), replay state
    if (isMock && transport.getConnectionState() === 'connected') {
      const snap = transport.getPlayerSnapshot();
      const sys: SystemStateSnapshot = transport.getSystemState();
      const castState = transport.getCastState();
      const channels = transport.getChannels();
      const welcome: CoreEvent = {
        type: 'WELCOME',
        protocolVersion: 1,
        player: snap,
        channels,
      };
      const sysEv: CoreEvent = { type: 'SYSTEM_STATE', system: sys };
      const castEv: CoreEvent = { type: 'CAST_STATE', cast: castState };
      canvasBridge.emitEvent(welcome);
      canvasBridge.emitEvent(sysEv);
      canvasBridge.emitEvent(castEv);
      handleCoreEventForToolbar(welcome);
      handleCoreEventForToolbar(sysEv);
      handleCoreEventForToolbar(castEv);

      for (const ch of channels) {
        const programs = transport.getEpgPrograms(ch.id);
        canvasBridge.emitEvent({
          type: 'EPG_SLICE',
          channelId: ch.id,
          programs,
        });
      }
    }

    onBridgeReady?.({ transport, canvasBridge });

    return () => {
      mountedApp.unmount();
      unsubEvent();
      unsubKey?.();
      unsubPointer?.();
      if (isMock) {
        transport.setPreviewCapturer(null);
      }
      canvasBridge.destroy();
    };
  }, [
    transport,
    baseHttpUrl,
    parsedOptions.lang,
    handleCoreEventForToolbar,
    onBridgeReady,
  ]);

  // Manage connection lifecycle & global keyboard shortcuts
  useEffect(() => {
    const unsubConn = transport.onConnectionState((state) => {
      setConnectionState(state);
    });
    setConnectionState(transport.getConnectionState());

    if (transport.getConnectionState() === 'disconnected') {
      void transport.connect();
    }

    return () => {
      unsubConn();
      if (!providedTransport) {
        transport.disconnect();
      }
    };
  }, [transport, providedTransport]);

  useEffect(() => {
    if (viewMode === 'remote') {
      return undefined;
    }
    const handleKeyDown = (e: KeyboardEvent) => {
      const cmd = mapKeyboardEventToCommand(e);
      if (!cmd) return;
      e.preventDefault();
      transport.sendCommand(cmd);
    };
    window.addEventListener('keydown', handleKeyDown);
    return () => {
      window.removeEventListener('keydown', handleKeyDown);
    };
  }, [transport, viewMode]);

  // Toolbar Actions
  const handleSimulateError = () => {
    setFaultArmed(true);
    transport.sendCommand({
      type: 'INJECT_MOCK_FAULT',
      fault: 'next_command_error',
      code: 'STREAM_UNAVAILABLE',
    });
  };

  const handleLatencyChange = (ms: number) => {
    setLatencyMs(ms);
    transport.sendCommand({
      type: 'INJECT_MOCK_FAULT',
      fault: 'latency_ms',
      latencyMs: ms,
    });
  };

  const handleLanguageChange = (nextLang: LocaleCode) => {
    setLocale(nextLang);
    transport.sendCommand({
      type: 'SET_SYSTEM_PREF',
      txId: nextTxId(),
      lang: nextLang,
    });
  };

  const returnToShellIfCast = () => {
    if (cast.owner !== 'shell') {
      transport.sendCommand({
        type: 'CAST_CONTROL',
        txId: nextTxId(),
        action: 'return_shell',
      });
    }
  };

  const triggerScenario = (
    scenario:
      | 'live'
      | 'archive'
      | 'vod'
      | 'youtube'
      | 'airplay'
      | 'miracast'
      | 'onboarding'
      | 'return_shell'
  ) => {
    switch (scenario) {
      case 'live':
        returnToShellIfCast();
        transport.sendCommand({
          type: 'PLAY_CHANNEL',
          txId: nextTxId(),
          channelId: 'ch_stb',
        });
        break;
      case 'archive':
        returnToShellIfCast();
        transport.sendCommand({
          type: 'PLAY_CHANNEL',
          txId: nextTxId(),
          channelId: 'ch_stb',
          startTimestampMs: Date.now() - 45 * 60_000,
        });
        break;
      case 'vod':
        returnToShellIfCast();
        transport.sendCommand({
          type: 'PLAY_CONTENT',
          txId: nextTxId(),
          source: 'vod',
          contentId: 'vod_dune2',
        });
        break;
      case 'youtube':
        returnToShellIfCast();
        transport.sendCommand({
          type: 'PLAY_CONTENT',
          txId: nextTxId(),
          source: 'youtube',
          contentId: 'yt_carpathians_4k',
        });
        break;
      case 'airplay':
        transport.sendCommand({
          type: 'MOCK_SIMULATE_CAST',
          owner: 'airplay',
        });
        break;
      case 'miracast':
        transport.sendCommand({
          type: 'MOCK_SIMULATE_CAST',
          owner: 'miracast',
        });
        break;
      case 'onboarding':
        returnToShellIfCast();
        transport.sendCommand({
          type: 'ONBOARDING_ACTION',
          txId: nextTxId(),
          service: 'youtube',
          flow: 'signin',
          action: 'start',
        });
        break;
      case 'return_shell':
        transport.sendCommand({
          type: 'CAST_CONTROL',
          txId: nextTxId(),
          action: 'return_shell',
        });
        break;
    }
  };

  const showTv = viewMode === 'split' || viewMode === 'tv';
  const showRemote = viewMode === 'split' || viewMode === 'remote';
  const videoPlaying = player.mode !== 'idle';

  return (
    <div className="sim-shell" data-testid="simulator-app">
      {/* Compact Simulator Toolbar */}
      <header className="sim-toolbar" data-testid="sim-toolbar">
        <div className="sim-toolbar__group">
          <span className="sim-toolbar__brand">tvOS Simulator</span>
          <span
            className={`sim-badge ${isDemo ? 'sim-badge--demo' : 'sim-badge--live'}`}
            data-testid="sim-mode-badge"
          >
            {isDemo ? 'DEMO' : `LIVE: ${parsedOptions.host}`}
          </span>
          <span className="sim-badge" data-testid="sim-conn-status">
            <span className={`sim-dot sim-dot--${connectionState}`} />
            {connectionState}
          </span>
        </div>

        <div className="sim-toolbar__group">
          <button
            type="button"
            data-testid="sim-fault-btn"
            className={`sim-btn sim-btn--danger ${faultArmed ? 'sim-btn--armed' : ''}`}
            onClick={handleSimulateError}
          >
            {faultArmed ? 'Error Armed (next txId)' : 'Simulate Error (next txId)'}
          </button>

          <label className="sim-label" htmlFor="sim-latency-select">
            Latency
          </label>
          <select
            id="sim-latency-select"
            data-testid="sim-latency-select"
            className="sim-select"
            value={latencyMs}
            onChange={(e) => handleLatencyChange(Number(e.target.value))}
          >
            <option value={0}>0ms</option>
            <option value={60}>60ms</option>
            <option value={150}>150ms</option>
            <option value={500}>500ms</option>
          </select>

          <span className="sim-sep" aria-hidden="true" />

          <button
            type="button"
            className="sim-btn"
            data-testid="scenario-live"
            onClick={() => triggerScenario('live')}
          >
            Live TV
          </button>
          <button
            type="button"
            className="sim-btn"
            data-testid="scenario-archive"
            onClick={() => triggerScenario('archive')}
          >
            DVR Archive
          </button>
          <button
            type="button"
            className="sim-btn"
            data-testid="scenario-vod"
            onClick={() => triggerScenario('vod')}
          >
            VOD
          </button>
          <button
            type="button"
            className="sim-btn"
            data-testid="scenario-youtube"
            onClick={() => triggerScenario('youtube')}
          >
            YouTube
          </button>
          <button
            type="button"
            className="sim-btn"
            data-testid="scenario-airplay"
            onClick={() => triggerScenario('airplay')}
          >
            AirPlay Cast
          </button>
          <button
            type="button"
            className="sim-btn"
            data-testid="scenario-miracast"
            onClick={() => triggerScenario('miracast')}
          >
            Miracast
          </button>
          <button
            type="button"
            className="sim-btn"
            data-testid="scenario-onboarding"
            onClick={() => triggerScenario('onboarding')}
          >
            Onboarding
          </button>
          <button
            type="button"
            className="sim-btn"
            data-testid="scenario-return-shell"
            onClick={() => triggerScenario('return_shell')}
          >
            Return to Shell
          </button>
        </div>

        <div className="sim-toolbar__group">
          {(['ru', 'uk', 'en'] as const).map((langCode) => (
            <button
              key={langCode}
              type="button"
              data-testid={`sim-lang-${langCode}`}
              className={`sim-btn ${locale === langCode ? 'sim-btn--active' : ''}`}
              onClick={() => handleLanguageChange(langCode)}
            >
              {langCode.toUpperCase()}
            </button>
          ))}

          <span className="sim-sep" aria-hidden="true" />

          <a
            href={buildViewHref(activeSearch, 'split')}
            data-testid="view-link-split"
            className={`sim-btn ${viewMode === 'split' ? 'sim-btn--active' : ''}`}
          >
            Split
          </a>
          <a
            href={buildViewHref(activeSearch, 'tv')}
            data-testid="view-link-tv"
            className={`sim-btn ${viewMode === 'tv' ? 'sim-btn--active' : ''}`}
          >
            TV Only
          </a>
          <a
            href={buildViewHref(activeSearch, 'remote')}
            data-testid="view-link-remote"
            className={`sim-btn ${viewMode === 'remote' ? 'sim-btn--active' : ''}`}
          >
            Remote Only
          </a>
        </div>
      </header>

      {/* Non-crashing Reconnecting / Offline Banner in ?host= mode */}
      {!isDemo && connectionState !== 'connected' && (
        <div className="sim-conn-banner" data-testid="sim-connection-banner" role="status">
          <span>
            {connectionState === 'reconnecting'
              ? `Reconnecting to ws://${parsedOptions.host}/ws — remote device offline (auto-retry active)`
              : connectionState === 'connecting'
                ? `Connecting to ws://${parsedOptions.host}/ws...`
                : `Disconnected from ws://${parsedOptions.host}/ws`}
          </span>
          <span>{t(locale, 'common.loading')}</span>
        </div>
      )}

      {/* Split-Screen / Single-Pane Stage */}
      <main className={`sim-stage sim-stage--${viewMode}`}>
        {showTv && (
          <section className="sim-tv-pane" aria-label="TV Display">
            <div className="sim-tv-bezel" data-testid="sim-tv-bezel">
              {/* Simulated Hardware Video / DRM Backdrop Plane */}
              <div
                className={`sim-video-plane ${
                  videoPlaying ? 'sim-video-plane--playing' : ''
                } ${videoPlaying && player.paused ? 'sim-video-plane--paused' : ''}`}
                data-testid="sim-video-plane"
              >
                <div className="sim-video-plane__scan" />
                <div className="sim-video-plane__hud">
                  <div className="sim-video-plane__badges">
                    <span className="sim-video-pill sim-video-pill--mode">
                      HW VIDEO PLANE · {player.mode.toUpperCase()}
                    </span>
                    {player.drmProtected && (
                      <span
                        className="sim-video-pill sim-video-pill--drm"
                        data-testid="sim-drm-badge"
                      >
                        DRM PROTECTED
                      </span>
                    )}
                    {videoPlaying && (
                      <span className="sim-video-pill">
                        {player.abrCap ?? '1080p'} · {player.speed}x
                        {player.paused ? ' · PAUSED' : ''}
                      </span>
                    )}
                  </div>
                  <div className="sim-video-plane__title">
                    {player.title ?? 'Standby Video Layer'}
                  </div>
                  <div className="sim-video-plane__sub">
                    {videoPlaying
                      ? `Source: ${player.sourceApp ?? 'sweettv'} · 1920×1080 UI Canvas Overlay`
                      : 'Hardware video decoder idle'}
                  </div>
                </div>
              </div>

              {/* 1920x1080 Transparent UI Plane Canvas */}
              <canvas
                ref={canvasRef}
                width={1920}
                height={1080}
                className="sim-tv-canvas"
                data-testid="tv-canvas"
              />
            </div>
            <div className="sim-tv-hint">
              Keys: Arrows = LRUD · Enter = OK · Esc/Backspace = Back · Space = Play/Pause · M = Mute · I = Info · Home · PgUp/PgDn · 0–9 = Channel Jump
            </div>
          </section>
        )}

        {showRemote && (
          <section className="sim-remote-pane" aria-label="Phone Remote">
            <div className="sim-phone-frame" data-testid="sim-phone-frame">
              <div className="sim-phone-screen">
                <PhoneRemoteApp
                  transport={transport}
                  initialLocale={parsedOptions.lang ?? DEFAULT_LOCALE}
                  baseHttpUrl={baseHttpUrl}
                />
              </div>
            </div>
          </section>
        )}
      </main>
    </div>
  );
};
