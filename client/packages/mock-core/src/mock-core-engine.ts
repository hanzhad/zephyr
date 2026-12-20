import {
  LIVE_EDGE_SNAP_THRESHOLD_MS,
  containsSecretPattern,
  decodePreviewFrame,
  decodeTouchDelta,
  encodePreviewFrame,
  encodeTouchDelta,
  findProgramsAtPosition,
  sanitizeOnboardingInput,
  type AbrCap,
  type CastOwner,
  type CastStateSnapshot,
  type ChannelSummary,
  type ClientCommand,
  type CommandErrorCode,
  type CoreEvent,
  type CoreTransport,
  type EpgProgram,
  type LocaleCode,
  type NavigationKey,
  type OnboardingDoc,
  type PlayerSnapshot,
  type PreviewFrame,
  type QuickResumeCapsule,
  type SceneOp,
  type SystemStateSnapshot,
  type TouchDeltaFrame,
  type TransportConnectionState,
  type TvOsHostBridge,
  type TvOsHostEvent,
  type VodCatalogItem,
} from '@tvos/protocol';
import {
  createDemoDataset,
  createDemoOnboardingDoc,
  getCatalogMeta,
  resolveNextUpEpisode,
  type DemoDataset,
} from './demo-data.js';

export type PreviewCapturer = () =>
  | Uint8Array
  | null
  | Promise<Uint8Array | null>;

export interface VirtualPointerState {
  x: number;
  y: number;
  visible: boolean;
  lastTapMs: number;
  scrollDx: number;
  scrollDy: number;
}

export interface MockCoreEngineOptions {
  nowMs?: () => number;
  latencyMs?: number;
  tickIntervalMs?: number;
  autoStartTimers?: boolean;
  initialLang?: LocaleCode;
  initialChannelId?: string | null;
}

const DEFAULT_LATENCY_MS = 60;
const DEFAULT_TICK_INTERVAL_MS = 5000;
const LIVE_ARCHIVE_HYSTERESIS_MS = 3000;
const HIGH_SPEED_ABR_THRESHOLD = 1.25;
const SCROLL_KEY_THRESHOLD = 24;
const HOUR_MS = 3_600_000;
const DAY_MS = 24 * HOUR_MS;
const EPG_SLOT_MS = 90 * 60_000;
const MAX_SEND_TEXT_CHARS = 160;

function clamp(value: number, min: number, max: number): number {
  if (max <= min) return min;
  if (value < min) return min;
  if (value > max) return max;
  return value;
}

function clonePlayer(player: PlayerSnapshot): PlayerSnapshot {
  return {
    ...player,
    window: { ...player.window },
  };
}

function cloneSystem(system: SystemStateSnapshot): SystemStateSnapshot {
  return {
    ...system,
    favourites: [...system.favourites],
    resumePositions: Object.fromEntries(
      Object.entries(system.resumePositions).map(([k, v]) => [k, { ...v }])
    ),
    ytProfiles: system.ytProfiles?.map((p) => ({ ...p })),
  };
}

function cloneCast(cast: CastStateSnapshot): CastStateSnapshot {
  return { ...cast };
}

function cloneOnboardingDoc(doc: OnboardingDoc): OnboardingDoc {
  return sanitizeOnboardingInput({
    ...doc,
    kicker: doc.kicker ? { ...doc.kicker } : undefined,
    title: { ...doc.title },
    steps: doc.steps.map((s) => ({ ...s })),
    hint: doc.hint ? { ...doc.hint } : undefined,
    warn: doc.warn ? { ...doc.warn } : undefined,
    chips: doc.chips?.map((row) => row.map((c) => ({ ...c }))),
    items: doc.items?.map((item) => ({ ...item })),
  });
}

function hasTxId(
  cmd: ClientCommand
): cmd is Extract<ClientCommand, { txId: number }> {
  return 'txId' in cmd && typeof cmd.txId === 'number';
}

export class MockCoreEngine implements CoreTransport {
  private readonly nowMs: () => number;
  private readonly baseLatencyMs: number;
  private latencyMs: number;
  private readonly tickIntervalMs: number;
  private readonly autoStartTimers: boolean;

  private readonly dataset: DemoDataset;
  private extendedEpgByChannel: Map<string, EpgProgram[]> | null = null;
  private player: PlayerSnapshot;
  private system: SystemStateSnapshot;
  private cast: CastStateSnapshot;
  private onboardingDocs: OnboardingDoc[];
  private quickResumeCapsules: QuickResumeCapsule[];
  private lastCatalogCommand: Extract<ClientCommand, { type: 'LOAD_CATALOG' }> | null = null;
  private lastSyncMs: number;

  private connectionState: TransportConnectionState = 'disconnected';
  private nextCommandFault: CommandErrorCode | null = null;
  private tickTimer: ReturnType<typeof setInterval> | null = null;
  private previewTimer: ReturnType<typeof setInterval> | null = null;
  private readonly pendingTimers = new Set<ReturnType<typeof setTimeout>>();

  private previewCapturer: PreviewCapturer | null = null;
  private previewEnabled = false;
  private previewFps: 10 | 15 = 10;

  private pointer: VirtualPointerState = {
    x: 960,
    y: 540,
    visible: false,
    lastTapMs: 0,
    scrollDx: 0,
    scrollDy: 0,
  };
  private scrollAccX = 0;
  private scrollAccY = 0;

  private readonly eventListeners = new Set<(event: CoreEvent) => void>();
  private readonly keyListeners = new Set<
    (event: { type: 'KEY_INPUT'; key: NavigationKey; repeat: boolean }) => void
  >();
  private readonly previewListeners = new Set<(frame: PreviewFrame) => void>();
  private readonly connectionListeners = new Set<
    (state: TransportConnectionState) => void
  >();
  private readonly pointerListeners = new Set<
    (pointer: VirtualPointerState) => void
  >();

  constructor(options: MockCoreEngineOptions = {}) {
    this.nowMs = options.nowMs ?? (() => Date.now());
    this.baseLatencyMs = Math.max(0, options.latencyMs ?? DEFAULT_LATENCY_MS);
    this.latencyMs = this.baseLatencyMs;
    this.tickIntervalMs = Math.max(
      100,
      options.tickIntervalMs ?? DEFAULT_TICK_INTERVAL_MS
    );
    this.autoStartTimers = options.autoStartTimers ?? true;

    const anchorMs = this.nowMs();
    this.lastSyncMs = anchorMs;
    this.dataset = createDemoDataset(anchorMs, options.initialLang ?? 'ru');
    this.system = this.dataset.system;
    this.cast = this.dataset.cast;
    this.onboardingDocs = this.dataset.onboardingDocs;
    this.quickResumeCapsules = this.dataset.quickResumeCapsules;

    const initialChannelId =
      options.initialChannelId === undefined ? 'ch_stb' : options.initialChannelId;
    this.player = this.buildInitialPlayer(initialChannelId, anchorMs);
  }

  private buildInitialPlayer(
    channelId: string | null,
    now: number
  ): PlayerSnapshot {
    if (channelId) {
      const ch = this.dataset.channels.find((c) => c.id === channelId);
      if (ch) {
        const minSeekMs =
          ch.archiveHours > 0 ? now - ch.archiveHours * 3_600_000 : now;
        const { currentProgram } = findProgramsAtPosition(
          this.dataset.epgPrograms,
          ch.id,
          now
        );
        return {
          serverTimeMs: now,
          lastAckTxId: 0,
          mode: 'live',
          channelId: ch.id,
          contentId: null,
          paused: false,
          speed: 1,
          positionMs: now,
          bufferedAheadMs: 12_000,
          window: {
            minSeekMs,
            maxSeekMs: now,
            seekable: ch.archiveHours > 0,
          },
          sourceApp: 'sweettv',
          programId: currentProgram?.id ?? null,
          episodeId: null,
          title: currentProgram?.title ?? ch.title,
          posterUri: currentProgram?.posterUri ?? ch.logoUri,
          volume: 65,
          muted: false,
          abrCap: this.system.qualityCap,
          drmProtected: true,
        };
      }
    }

    return {
      serverTimeMs: now,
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
      abrCap: this.system.qualityCap,
      drmProtected: false,
    };
  }

  connect(): void {
    if (this.connectionState === 'connected') {
      return;
    }
    this.syncInternal(false);
    this.setConnectionState('connected');

    const now = this.nowMs();
    this.emitEvent({
      type: 'WELCOME',
      protocolVersion: 1,
      player: clonePlayer({ ...this.player, serverTimeMs: now }),
      channels: this.getChannels(),
    });
    this.emitEvent({
      type: 'SYSTEM_STATE',
      system: cloneSystem(this.system),
    });
    this.emitEvent({
      type: 'CAST_STATE',
      cast: cloneCast(this.cast),
    });
    this.emitEvent({
      type: 'QUICK_RESUME_LIST',
      capsules: this.quickResumeCapsules.map((c) => ({
        ...c,
        navStack: c.navStack.map((n) => ({ ...n })),
        mediaRef: c.mediaRef ? { ...c.mediaRef } : null,
      })),
    });
    this.emitEvent({
      type: 'ONBOARDING_STATE',
      docs: this.onboardingDocs.map(cloneOnboardingDoc),
    });

    for (const ch of this.dataset.channels) {
      const programs = this.dataset.epgPrograms
        .filter((p) => p.channelId === ch.id)
        .map((p) => ({ ...p }));
      this.emitEvent({
        type: 'EPG_SLICE',
        channelId: ch.id,
        programs,
      });
    }

    if (this.autoStartTimers && this.tickTimer === null) {
      this.tickTimer = setInterval(() => {
        this.tick();
      }, this.tickIntervalMs);
    }
  }

  disconnect(): void {
    if (this.tickTimer !== null) {
      clearInterval(this.tickTimer);
      this.tickTimer = null;
    }
    this.stopPreviewTimer();
    for (const timer of this.pendingTimers) {
      clearTimeout(timer);
    }
    this.pendingTimers.clear();
    this.previewEnabled = false;
    this.setConnectionState('disconnected');
  }

  getConnectionState(): TransportConnectionState {
    return this.connectionState;
  }

  onEvent(cb: (event: CoreEvent) => void): () => void {
    this.eventListeners.add(cb);
    return () => {
      this.eventListeners.delete(cb);
    };
  }

  onKeyInput(
    cb: (event: { type: 'KEY_INPUT'; key: NavigationKey; repeat: boolean }) => void
  ): () => void {
    this.keyListeners.add(cb);
    return () => {
      this.keyListeners.delete(cb);
    };
  }

  onPreviewFrame(cb: (frame: PreviewFrame) => void): () => void {
    this.previewListeners.add(cb);
    return () => {
      this.previewListeners.delete(cb);
    };
  }

  onConnectionState(
    cb: (state: TransportConnectionState) => void
  ): () => void {
    this.connectionListeners.add(cb);
    return () => {
      this.connectionListeners.delete(cb);
    };
  }

  onPointerState(cb: (pointer: VirtualPointerState) => void): () => void {
    this.pointerListeners.add(cb);
    return () => {
      this.pointerListeners.delete(cb);
    };
  }

  setPreviewCapturer(capturer: PreviewCapturer | null): void {
    this.previewCapturer = capturer;
  }

  createBridgeAdapter(flushOps: (ops: SceneOp[]) => void): TvOsHostBridge {
    return {
      flushOps,
      sendCommand: (cmd: ClientCommand) => {
        this.sendCommand(cmd);
      },
      onEvent: (cb: (event: TvOsHostEvent) => void) => {
        const unsubCore = this.onEvent((event) => cb(event));
        const unsubKey = this.onKeyInput((event) => cb(event));

        if (this.connectionState === 'connected') {
          const now = this.nowMs();
          this.syncInternal(false);
          cb({
            type: 'WELCOME',
            protocolVersion: 1,
            player: clonePlayer({ ...this.player, serverTimeMs: now }),
            channels: this.getChannels(),
          });
          cb({ type: 'SYSTEM_STATE', system: cloneSystem(this.system) });
          cb({ type: 'CAST_STATE', cast: cloneCast(this.cast) });
          cb({
            type: 'QUICK_RESUME_LIST',
            capsules: this.quickResumeCapsules.map((c) => ({
              ...c,
              navStack: c.navStack.map((n) => ({ ...n })),
              mediaRef: c.mediaRef ? { ...c.mediaRef } : null,
            })),
          });
          cb({
            type: 'ONBOARDING_STATE',
            docs: this.onboardingDocs.map(cloneOnboardingDoc),
          });
        }

        return () => {
          unsubCore();
          unsubKey();
        };
      },
    };
  }

  getPlayerSnapshot(): PlayerSnapshot {
    this.syncInternal(false);
    return clonePlayer(this.player);
  }

  getSystemState(): SystemStateSnapshot {
    return cloneSystem(this.system);
  }

  getCastState(): CastStateSnapshot {
    return cloneCast(this.cast);
  }

  getChannels(): ChannelSummary[] {
    return this.dataset.channels.map((ch) => ({
      ...ch,
      categories: ch.categories ? [...ch.categories] : undefined,
    }));
  }

  getEpgPrograms(channelId?: string): EpgProgram[] {
    const list = channelId
      ? this.dataset.epgPrograms.filter((p) => p.channelId === channelId)
      : this.dataset.epgPrograms;
    return list.map((p) => ({ ...p }));
  }

  getPointerState(): VirtualPointerState {
    return { ...this.pointer };
  }

  sync(): PlayerSnapshot {
    this.syncInternal(true);
    return clonePlayer(this.player);
  }

  tick(): void {
    const emitted = this.syncInternal(true);
    if (!emitted && this.player.mode !== 'idle') {
      this.emitPlayerState();
    }
  }

  sendTouchDelta(frame: TouchDeltaFrame): void {
    const encoded = encodeTouchDelta(frame);
    const decoded = decodeTouchDelta(encoded);
    const now = this.nowMs();

    if (decoded.scroll) {
      this.scrollAccX += decoded.dx;
      this.scrollAccY += decoded.dy;
      this.pointer = {
        ...this.pointer,
        visible: true,
        scrollDx: decoded.dx,
        scrollDy: decoded.dy,
      };
      this.notifyPointerListeners();

      while (Math.abs(this.scrollAccY) >= SCROLL_KEY_THRESHOLD) {
        if (this.scrollAccY > 0) {
          this.scrollAccY -= SCROLL_KEY_THRESHOLD;
          this.emitKeyInput('DOWN', false);
        } else {
          this.scrollAccY += SCROLL_KEY_THRESHOLD;
          this.emitKeyInput('UP', false);
        }
      }
      while (Math.abs(this.scrollAccX) >= SCROLL_KEY_THRESHOLD) {
        if (this.scrollAccX > 0) {
          this.scrollAccX -= SCROLL_KEY_THRESHOLD;
          this.emitKeyInput('RIGHT', false);
        } else {
          this.scrollAccX += SCROLL_KEY_THRESHOLD;
          this.emitKeyInput('LEFT', false);
        }
      }
      if (decoded.phaseEnd) {
        this.scrollAccX = 0;
        this.scrollAccY = 0;
      }
      return;
    }

    this.pointer = {
      x: clamp(this.pointer.x + decoded.dx, 0, 1920),
      y: clamp(this.pointer.y + decoded.dy, 0, 1080),
      visible: true,
      lastTapMs: decoded.tap ? now : this.pointer.lastTapMs,
      scrollDx: 0,
      scrollDy: 0,
    };
    this.notifyPointerListeners();

    if (decoded.tap) {
      this.emitKeyInput('OK', false);
    }
    if (decoded.rightClick) {
      this.emitKeyInput('BACK', false);
    }
  }

  async capturePreviewOnce(): Promise<PreviewFrame | null> {
    if (!this.previewCapturer) {
      return null;
    }
    try {
      const rawJpeg = await this.previewCapturer();
      if (!(rawJpeg instanceof Uint8Array) || rawJpeg.byteLength === 0) {
        return null;
      }
      const encoded = encodePreviewFrame({
        drmMasked: Boolean(this.player.drmProtected),
        timestampMs: Math.max(0, Math.round(this.nowMs())) >>> 0,
        jpeg: rawJpeg,
      });
      const frame = decodePreviewFrame(encoded);
      for (const listener of this.previewListeners) {
        listener(frame);
      }
      return frame;
    } catch {
      return null;
    }
  }

  sendCommand(cmd: ClientCommand): void {
    // Immediate control / realtime commands
    if (cmd.type === 'INJECT_MOCK_FAULT') {
      if (cmd.fault === 'next_command_error') {
        this.nextCommandFault = cmd.code ?? 'STREAM_UNAVAILABLE';
      } else if (cmd.fault === 'latency_ms') {
        this.latencyMs = Math.max(0, cmd.latencyMs ?? DEFAULT_LATENCY_MS);
      } else if (cmd.fault === 'clear') {
        this.nextCommandFault = null;
        this.latencyMs = this.baseLatencyMs;
      }
      return;
    }

    if (cmd.type === 'KEY_INPUT') {
      this.handleKeyInput(cmd.key, cmd.repeat);
      return;
    }

    if (cmd.type === 'SET_PREVIEW_STREAM') {
      this.handleSetPreviewStream(cmd.enabled, cmd.fps ?? 10);
      return;
    }

    if (this.latencyMs <= 0) {
      this.executeCommand(cmd);
      return;
    }

    const timer = setTimeout(() => {
      this.pendingTimers.delete(timer);
      this.executeCommand(cmd);
    }, this.latencyMs);
    this.pendingTimers.add(timer);
  }

  private handleKeyInput(key: NavigationKey, repeat: boolean): void {
    if (key === 'HOME' && !repeat) {
      this.pointer = { ...this.pointer, visible: false };
      this.notifyPointerListeners();
      // Clear finished/cancelled onboarding docs when returning Home
      if (
        this.onboardingDocs.some(
          (d) => d.state === 'done' || d.state === 'cancelled'
        )
      ) {
        this.onboardingDocs = this.onboardingDocs.filter(
          (d) => d.state === 'active'
        );
        this.emitEvent({
          type: 'ONBOARDING_STATE',
          docs: this.onboardingDocs.map(cloneOnboardingDoc),
        });
      }
    }
    this.emitKeyInput(key, repeat);
  }

  private handleSetPreviewStream(enabled: boolean, fps: 10 | 15): void {
    this.previewEnabled = enabled;
    this.previewFps = fps === 15 ? 15 : 10;
    this.stopPreviewTimer();
    if (!enabled) {
      return;
    }
    void this.capturePreviewOnce();
    if (this.autoStartTimers) {
      const intervalMs = Math.max(33, Math.round(1000 / this.previewFps));
      this.previewTimer = setInterval(() => {
        if (this.previewEnabled) {
          void this.capturePreviewOnce();
        }
      }, intervalMs);
    }
  }

  private stopPreviewTimer(): void {
    if (this.previewTimer !== null) {
      clearInterval(this.previewTimer);
      this.previewTimer = null;
    }
  }

  private executeCommand(cmd: ClientCommand): void {
    this.syncInternal(false);

    // Fault injection: fails strictly the next tx-bearing command with its exact txId
    if (hasTxId(cmd) && this.nextCommandFault !== null) {
      const faultCode = this.nextCommandFault;
      this.nextCommandFault = null;
      this.emitCommandError(
        cmd.txId,
        faultCode,
        `Injected mock fault: ${faultCode}`
      );
      return;
    }

    switch (cmd.type) {
      case 'PLAY_CHANNEL':
        this.handlePlayChannel(cmd);
        break;
      case 'PLAY_CONTENT':
        this.handlePlayContent(cmd);
        break;
      case 'SEEK_TO':
        this.handleSeekTo(cmd);
        break;
      case 'SET_PAUSED':
        this.handleSetPaused(cmd);
        break;
      case 'SET_SPEED':
        this.handleSetSpeed(cmd);
        break;
      case 'STEP_PROGRAM':
        this.handleStepProgram(cmd);
        break;
      case 'STOP_PLAYBACK':
        this.handleStopPlayback(cmd.txId);
        break;
      case 'SET_VOLUME':
        this.handleSetVolume(cmd);
        break;
      case 'TOGGLE_FAVOURITE':
        this.handleToggleFavourite(cmd);
        break;
      case 'SAVE_QUICK_RESUME':
        this.handleSaveQuickResume(cmd.capsule);
        break;
      case 'LOAD_CATALOG':
        this.handleLoadCatalog(cmd);
        break;
      case 'LOAD_VOD_DETAIL':
        this.handleLoadVodDetail(cmd);
        break;
      case 'SEND_TEXT':
        this.handleSendText(cmd);
        break;
      case 'SUBSCRIBE_EPG':
        this.handleSubscribeEpg(cmd);
        break;
      case 'CAST_CONTROL':
        this.handleCastControl(cmd);
        break;
      case 'MOCK_SIMULATE_CAST':
        this.handleMockSimulateCast(cmd.owner, cmd.appName);
        break;
      case 'CEC_CONTROL':
        this.handleCecControl(cmd);
        break;
      case 'ONBOARDING_ACTION':
        this.handleOnboardingAction(cmd);
        break;
      case 'SET_SYSTEM_PREF':
        this.handleSetSystemPref(cmd);
        break;
      default:
        break;
    }
  }

  private handlePlayChannel(
    cmd: Extract<ClientCommand, { type: 'PLAY_CHANNEL' }>
  ): void {
    const ch = this.dataset.channels.find((c) => c.id === cmd.channelId);
    if (!ch) {
      this.emitCommandError(
        cmd.txId,
        'STREAM_UNAVAILABLE',
        `Channel not found: ${cmd.channelId}`
      );
      return;
    }

    const now = this.nowMs();
    const minSeekMs =
      ch.archiveHours > 0 ? now - ch.archiveHours * 3_600_000 : now;
    const liveEdgeMs = now;
    const seekable = ch.archiveHours > 0;

    let mode: 'live' | 'archive' = 'live';
    let targetPos = liveEdgeMs;

    if (cmd.startTimestampMs !== undefined) {
      if (!seekable || cmd.startTimestampMs < minSeekMs || cmd.startTimestampMs > liveEdgeMs) {
        this.emitCommandError(
          cmd.txId,
          'OUT_OF_WINDOW',
          'Requested archive timestamp is outside DVR window'
        );
        return;
      }
      targetPos = cmd.startTimestampMs;
      mode =
        liveEdgeMs - targetPos <= LIVE_EDGE_SNAP_THRESHOLD_MS
          ? 'live'
          : 'archive';
      if (mode === 'live') {
        targetPos = liveEdgeMs;
      }
    }

    const { currentProgram } = findProgramsAtPosition(
      this.dataset.epgPrograms,
      ch.id,
      targetPos
    );

    this.saveCurrentVodResumeIfNeeded(now);

    this.player = {
      ...this.player,
      serverTimeMs: now,
      lastAckTxId: cmd.txId,
      mode,
      channelId: ch.id,
      contentId: null,
      programId: currentProgram?.id ?? null,
      episodeId: null,
      title: currentProgram?.title ?? ch.title,
      posterUri: currentProgram?.posterUri ?? ch.logoUri,
      sourceApp: 'sweettv',
      paused: false,
      speed: 1,
      positionMs: targetPos,
      bufferedAheadMs: 12_000,
      window: {
        minSeekMs,
        maxSeekMs: liveEdgeMs,
        seekable,
      },
      abrCap: this.system.qualityCap,
      drmProtected: true,
    };

    this.emitPlayerState();
  }

  private handlePlayContent(
    cmd: Extract<ClientCommand, { type: 'PLAY_CONTENT' }>
  ): void {
    const now = this.nowMs();
    const match = this.findContentItem(cmd.source, cmd.contentId, cmd.episodeId);
    if (!match) {
      this.emitCommandError(
        cmd.txId,
        'STREAM_UNAVAILABLE',
        `Content not found: ${cmd.contentId}`
      );
      return;
    }

    const { item } = match;
    let selectedEpisode = match.episode;
    let nextUpResumeMs = 0;

    if (!selectedEpisode && item.seasons && item.seasons.length > 0) {
      const nextUp = resolveNextUpEpisode(item, this.system.resumePositions);
      if (!nextUp) {
        this.emitCommandError(
          cmd.txId,
          'STREAM_UNAVAILABLE',
          `No playable episodes available for ${item.title}`
        );
        return;
      }
      selectedEpisode = nextUp.episode;
      nextUpResumeMs = nextUp.resumePositionMs;
    }

    if (selectedEpisode?.comingSoon) {
      this.emitCommandError(
        cmd.txId,
        'STREAM_UNAVAILABLE',
        `Episode ${selectedEpisode.title} is coming soon`
      );
      return;
    }

    const durationMs =
      selectedEpisode?.durationMs ??
      item.durationMs ??
      (item.isLive ? 0 : 5_400_000);
    const seekable = !item.isLive && durationMs > 0;

    let startOffset = 0;
    if (cmd.startOffsetMs !== undefined) {
      if (
        !Number.isFinite(cmd.startOffsetMs) ||
        cmd.startOffsetMs < 0 ||
        (seekable && cmd.startOffsetMs > durationMs)
      ) {
        this.emitCommandError(
          cmd.txId,
          'OUT_OF_WINDOW',
          'Requested startOffsetMs is outside content duration'
        );
        return;
      }
      startOffset = cmd.startOffsetMs;
    } else if (nextUpResumeMs > 0) {
      startOffset = nextUpResumeMs;
    } else {
      const resumeKey = selectedEpisode
        ? `vod:${item.id}:${selectedEpisode.id}`
        : `${cmd.source}:${item.id}`;
      const saved = this.system.resumePositions[resumeKey];
      if (saved && saved.positionMs > 0 && saved.positionMs < durationMs - 30_000) {
        startOffset = saved.positionMs;
      }
    }

    this.saveCurrentVodResumeIfNeeded(now);

    const displayTitle = selectedEpisode
      ? `${item.title} · ${selectedEpisode.title}`
      : item.title;

    this.player = {
      ...this.player,
      serverTimeMs: now,
      lastAckTxId: cmd.txId,
      mode: 'vod',
      channelId: null,
      contentId: item.id,
      programId: null,
      episodeId: selectedEpisode?.id ?? null,
      title: displayTitle,
      posterUri: selectedEpisode?.posterUri ?? item.posterUri,
      sourceApp: cmd.source === 'youtube' ? 'youtube' : 'sweettv',
      paused: false,
      speed: 1,
      positionMs: startOffset,
      bufferedAheadMs: 15_000,
      window: {
        minSeekMs: 0,
        maxSeekMs: durationMs,
        seekable,
      },
      abrCap: this.system.qualityCap,
      drmProtected: cmd.source === 'vod',
    };

    this.emitPlayerState();
  }

  private handleSeekTo(
    cmd: Extract<ClientCommand, { type: 'SEEK_TO' }>
  ): void {
    const now = this.nowMs();
    if (this.player.mode === 'idle') {
      this.emitCommandError(
        cmd.txId,
        'OUT_OF_WINDOW',
        'Cannot seek while player is idle'
      );
      return;
    }
    if (!this.player.window.seekable) {
      this.emitCommandError(
        cmd.txId,
        'OUT_OF_WINDOW',
        'Current stream does not support seeking'
      );
      return;
    }

    if (this.player.mode === 'vod') {
      if (
        !Number.isFinite(cmd.targetMs) ||
        cmd.targetMs < 0 ||
        cmd.targetMs > this.player.window.maxSeekMs
      ) {
        this.emitCommandError(
          cmd.txId,
          'OUT_OF_WINDOW',
          'Seek target is outside VOD duration'
        );
        return;
      }
      this.player = {
        ...this.player,
        serverTimeMs: now,
        lastAckTxId: cmd.txId,
        positionMs: cmd.targetMs,
      };
      this.emitPlayerState();
      return;
    }

    const ch = this.dataset.channels.find((c) => c.id === this.player.channelId);
    const liveEdgeMs = now;
    const minSeekMs =
      ch && ch.archiveHours > 0 ? now - ch.archiveHours * 3_600_000 : now;

    if (
      !Number.isFinite(cmd.targetMs) ||
      cmd.targetMs < minSeekMs ||
      cmd.targetMs > liveEdgeMs
    ) {
      this.emitCommandError(
        cmd.txId,
        'OUT_OF_WINDOW',
        'Seek target is outside DVR archive window'
      );
      return;
    }

    let nextMode: 'live' | 'archive' = this.player.mode;
    let nextPos = cmd.targetMs;
    let nextSpeed = this.player.speed;
    let nextAbrCap = this.player.abrCap ?? this.system.qualityCap;

    if (this.player.mode === 'live') {
      if (cmd.targetMs <= liveEdgeMs - LIVE_ARCHIVE_HYSTERESIS_MS) {
        nextMode = 'archive';
      } else {
        nextMode = 'live';
        nextPos = liveEdgeMs;
        nextSpeed = 1;
        nextAbrCap = this.system.qualityCap;
      }
    } else {
      if (liveEdgeMs - cmd.targetMs <= LIVE_EDGE_SNAP_THRESHOLD_MS) {
        nextMode = 'live';
        nextPos = liveEdgeMs;
        nextSpeed = 1;
        nextAbrCap = this.system.qualityCap;
      } else {
        nextMode = 'archive';
      }
    }

    const { currentProgram } = findProgramsAtPosition(
      this.dataset.epgPrograms,
      this.player.channelId,
      nextPos
    );

    this.player = {
      ...this.player,
      serverTimeMs: now,
      lastAckTxId: cmd.txId,
      mode: nextMode,
      speed: nextSpeed,
      abrCap: nextAbrCap,
      positionMs: nextPos,
      programId: currentProgram?.id ?? null,
      title: currentProgram?.title ?? ch?.title ?? this.player.title,
      posterUri: currentProgram?.posterUri ?? ch?.logoUri ?? this.player.posterUri,
      window: {
        minSeekMs,
        maxSeekMs: liveEdgeMs,
        seekable: Boolean(ch && ch.archiveHours > 0),
      },
    };

    this.emitPlayerState();
  }

  private handleSetPaused(
    cmd: Extract<ClientCommand, { type: 'SET_PAUSED' }>
  ): void {
    if (this.player.mode === 'idle') {
      this.emitCommandError(
        cmd.txId,
        'INVALID_COMMAND',
        'Cannot pause or resume while player is idle'
      );
      return;
    }

    const now = this.nowMs();
    this.player = {
      ...this.player,
      serverTimeMs: now,
      lastAckTxId: cmd.txId,
      paused: cmd.paused,
    };
    this.saveCurrentVodResumeIfNeeded(now);
    this.emitPlayerState();
  }

  private handleSetSpeed(
    cmd: Extract<ClientCommand, { type: 'SET_SPEED' }>
  ): void {
    if (
      cmd.speed !== 1 &&
      cmd.speed !== 1.25 &&
      cmd.speed !== 1.5 &&
      cmd.speed !== 2
    ) {
      this.emitCommandError(
        cmd.txId,
        'INVALID_COMMAND',
        `Unsupported playback speed: ${String(cmd.speed)}`
      );
      return;
    }
    if (this.player.mode === 'idle') {
      this.emitCommandError(
        cmd.txId,
        'INVALID_COMMAND',
        'Cannot set speed while player is idle'
      );
      return;
    }
    if (!this.player.window.seekable && cmd.speed !== 1) {
      this.emitCommandError(
        cmd.txId,
        'OUT_OF_WINDOW',
        'Speed changes are unavailable for non-seekable streams'
      );
      return;
    }

    const now = this.nowMs();
    const abrCap: AbrCap =
      cmd.speed > HIGH_SPEED_ABR_THRESHOLD ? '720p' : this.system.qualityCap;

    this.player = {
      ...this.player,
      serverTimeMs: now,
      lastAckTxId: cmd.txId,
      speed: cmd.speed,
      abrCap,
    };
    this.emitPlayerState();
  }

  private handleStepProgram(
    cmd: Extract<ClientCommand, { type: 'STEP_PROGRAM' }>
  ): void {
    const now = this.nowMs();
    if (this.player.mode === 'idle') {
      this.emitCommandError(
        cmd.txId,
        'INVALID_COMMAND',
        'Cannot step while player is idle'
      );
      return;
    }

    // Channel live / archive stepping
    if (
      (this.player.mode === 'live' || this.player.mode === 'archive') &&
      this.player.channelId
    ) {
      const chIdx = this.dataset.channels.findIndex(
        (c) => c.id === this.player.channelId
      );
      const ch = chIdx >= 0 ? this.dataset.channels[chIdx] : undefined;
      if (!ch) {
        this.emitCommandError(cmd.txId, 'STREAM_UNAVAILABLE', 'Channel missing');
        return;
      }

      const minSeekMs =
        ch.archiveHours > 0 ? now - ch.archiveHours * 3_600_000 : now;
      const liveEdgeMs = now;
      const { previousProgram, nextProgram } = findProgramsAtPosition(
        this.dataset.epgPrograms,
        ch.id,
        this.player.positionMs
      );

      if (cmd.direction === 'prev') {
        if (
          ch.archiveHours > 0 &&
          previousProgram &&
          previousProgram.canArchive !== false &&
          previousProgram.startMs >= minSeekMs
        ) {
          this.player = {
            ...this.player,
            serverTimeMs: now,
            lastAckTxId: cmd.txId,
            mode: 'archive',
            speed: 1,
            abrCap: this.system.qualityCap,
            positionMs: previousProgram.startMs,
            programId: previousProgram.id,
            title: previousProgram.title,
            posterUri: previousProgram.posterUri ?? ch.logoUri,
            window: { minSeekMs, maxSeekMs: liveEdgeMs, seekable: true },
          };
          this.emitPlayerState();
          return;
        }

        // Fall back to previous channel
        const prevCh =
          this.dataset.channels[
            (chIdx - 1 + this.dataset.channels.length) %
              this.dataset.channels.length
          ];
        this.switchToLiveChannel(prevCh, cmd.txId, now);
        return;
      }

      // cmd.direction === 'next'
      if (this.player.mode === 'archive') {
        if (nextProgram && nextProgram.startMs < liveEdgeMs - LIVE_EDGE_SNAP_THRESHOLD_MS) {
          this.player = {
            ...this.player,
            serverTimeMs: now,
            lastAckTxId: cmd.txId,
            mode: 'archive',
            speed: 1,
            abrCap: this.system.qualityCap,
            positionMs: nextProgram.startMs,
            programId: nextProgram.id,
            title: nextProgram.title,
            posterUri: nextProgram.posterUri ?? ch.logoUri,
            window: { minSeekMs, maxSeekMs: liveEdgeMs, seekable: true },
          };
          this.emitPlayerState();
          return;
        }
        // Jump to live edge
        this.switchToLiveChannel(ch, cmd.txId, now);
        return;
      }

      const nextCh =
        this.dataset.channels[(chIdx + 1) % this.dataset.channels.length];
      this.switchToLiveChannel(nextCh, cmd.txId, now);
      return;
    }

    // VOD / Series / Show / YouTube stepping
    if (this.player.mode === 'vod' && this.player.contentId) {
      const source: 'vod' | 'youtube' =
        this.player.sourceApp === 'youtube' ? 'youtube' : 'vod';
      const match = this.findContentItem(
        source,
        this.player.contentId,
        this.player.episodeId ?? undefined
      );

      if (match?.item.seasons && this.player.episodeId) {
        const flatEpisodes = match.item.seasons.flatMap((s) =>
          s.episodes.filter((ep) => !ep.comingSoon)
        );
        const curIdx = flatEpisodes.findIndex(
          (ep) => ep.id === this.player.episodeId
        );
        if (curIdx >= 0) {
          const targetIdx =
            cmd.direction === 'next' ? curIdx + 1 : curIdx - 1;
          if (targetIdx < 0 || targetIdx >= flatEpisodes.length) {
            this.emitCommandError(
              cmd.txId,
              'OUT_OF_WINDOW',
              'No more episodes in this direction'
            );
            return;
          }
          const targetEp = flatEpisodes[targetIdx];
          this.player = {
            ...this.player,
            serverTimeMs: now,
            lastAckTxId: cmd.txId,
            episodeId: targetEp.id,
            title: `${match.item.title} · ${targetEp.title}`,
            posterUri: targetEp.posterUri ?? match.item.posterUri,
            positionMs: 0,
            paused: false,
            speed: 1,
            abrCap: this.system.qualityCap,
            window: {
              minSeekMs: 0,
              maxSeekMs: targetEp.durationMs,
              seekable: targetEp.durationMs > 0,
            },
          };
          this.emitPlayerState();
          return;
        }
      }

      if (source === 'youtube') {
        const playableYt = this.dataset.youtubeItems.filter(
          (i) => i.kind === 'youtube_video'
        );
        const curIdx = playableYt.findIndex(
          (i) => i.id === this.player.contentId
        );
        if (curIdx >= 0 && playableYt.length > 0) {
          const nextIdx =
            cmd.direction === 'next'
              ? (curIdx + 1) % playableYt.length
              : (curIdx - 1 + playableYt.length) % playableYt.length;
          const nextItem = playableYt[nextIdx];
          const durationMs = nextItem.durationMs ?? 0;
          this.player = {
            ...this.player,
            serverTimeMs: now,
            lastAckTxId: cmd.txId,
            contentId: nextItem.id,
            episodeId: null,
            title: nextItem.title,
            posterUri: nextItem.posterUri,
            positionMs: 0,
            paused: false,
            speed: 1,
            abrCap: this.system.qualityCap,
            window: {
              minSeekMs: 0,
              maxSeekMs: durationMs,
              seekable: !nextItem.isLive && durationMs > 0,
            },
          };
          this.emitPlayerState();
          return;
        }
      }

      // Single movie: prev restarts at 0, next errors OUT_OF_WINDOW
      if (cmd.direction === 'prev') {
        this.player = {
          ...this.player,
          serverTimeMs: now,
          lastAckTxId: cmd.txId,
          positionMs: 0,
        };
        this.emitPlayerState();
      } else {
        this.emitCommandError(
          cmd.txId,
          'OUT_OF_WINDOW',
          'No next item for current playback'
        );
      }
    }
  }

  private switchToLiveChannel(
    ch: ChannelSummary,
    txId: number,
    now: number
  ): void {
    const minSeekMs =
      ch.archiveHours > 0 ? now - ch.archiveHours * 3_600_000 : now;
    const { currentProgram } = findProgramsAtPosition(
      this.dataset.epgPrograms,
      ch.id,
      now
    );
    this.player = {
      ...this.player,
      serverTimeMs: now,
      lastAckTxId: txId,
      mode: 'live',
      channelId: ch.id,
      contentId: null,
      programId: currentProgram?.id ?? null,
      episodeId: null,
      title: currentProgram?.title ?? ch.title,
      posterUri: currentProgram?.posterUri ?? ch.logoUri,
      sourceApp: 'sweettv',
      paused: false,
      speed: 1,
      positionMs: now,
      bufferedAheadMs: 12_000,
      window: {
        minSeekMs,
        maxSeekMs: now,
        seekable: ch.archiveHours > 0,
      },
      abrCap: this.system.qualityCap,
      drmProtected: true,
    };
    this.emitPlayerState();
  }

  private handleStopPlayback(txId: number): void {
    const now = this.nowMs();
    const savedResume = this.saveCurrentVodResumeIfNeeded(now);

    this.player = {
      ...this.player,
      serverTimeMs: now,
      lastAckTxId: txId,
      mode: 'idle',
      channelId: null,
      contentId: null,
      programId: null,
      episodeId: null,
      title: null,
      posterUri: null,
      sourceApp: null,
      paused: false,
      speed: 1,
      positionMs: 0,
      bufferedAheadMs: 0,
      window: {
        minSeekMs: 0,
        maxSeekMs: 0,
        seekable: false,
      },
      abrCap: this.system.qualityCap,
      drmProtected: false,
    };

    this.emitPlayerState();
    if (savedResume) {
      this.emitEvent({
        type: 'SYSTEM_STATE',
        system: cloneSystem(this.system),
      });
    }
  }

  private handleSetVolume(
    cmd: Extract<ClientCommand, { type: 'SET_VOLUME' }>
  ): void {
    const now = this.nowMs();
    const currentVol = this.player.volume ?? 100;
    const nextVol =
      cmd.volume !== undefined
        ? clamp(Math.round(cmd.volume), 0, 100)
        : cmd.delta !== undefined
          ? clamp(Math.round(currentVol + cmd.delta), 0, 100)
          : currentVol;

    this.player = {
      ...this.player,
      serverTimeMs: now,
      lastAckTxId: cmd.txId,
      volume: nextVol,
      muted: cmd.muted !== undefined ? cmd.muted : this.player.muted,
    };
    this.emitPlayerState();
  }

  private handleToggleFavourite(
    cmd: Extract<ClientCommand, { type: 'TOGGLE_FAVOURITE' }>
  ): void {
    const idx = this.system.favourites.indexOf(cmd.favKey);
    if (idx >= 0) {
      this.system.favourites.splice(idx, 1);
    } else {
      this.system.favourites.push(cmd.favKey);
    }
    const favSet = new Set(this.system.favourites);

    for (const ch of this.dataset.channels) {
      ch.favourite = favSet.has(`ch:${ch.id}`);
    }
    for (const item of this.dataset.vodItems) {
      item.favourite = favSet.has(`vod:${item.id}`);
    }
    for (const item of this.dataset.showItems) {
      item.favourite = favSet.has(`show:${item.id}`);
    }
    for (const item of this.dataset.youtubeItems) {
      item.favourite = favSet.has(`yt:${item.id}`);
    }

    this.player.lastAckTxId = cmd.txId;
    this.emitEvent({
      type: 'SYSTEM_STATE',
      system: cloneSystem(this.system),
    });
  }

  private handleSaveQuickResume(capsule: QuickResumeCapsule): void {
    const cleanCapsule: QuickResumeCapsule = {
      ...capsule,
      navStack: capsule.navStack.map((n) => ({ ...n })),
      mediaRef: capsule.mediaRef ? { ...capsule.mediaRef } : null,
      updatedAtMs: capsule.updatedAtMs || this.nowMs(),
    };
    const rest = this.quickResumeCapsules.filter(
      (c) => c.appId !== cleanCapsule.appId
    );
    this.quickResumeCapsules = [cleanCapsule, ...rest];
    this.emitEvent({
      type: 'QUICK_RESUME_LIST',
      capsules: this.quickResumeCapsules.map((c) => ({
        ...c,
        navStack: c.navStack.map((n) => ({ ...n })),
        mediaRef: c.mediaRef ? { ...c.mediaRef } : null,
      })),
    });
  }

  private handleLoadCatalog(
    cmd: Extract<ClientCommand, { type: 'LOAD_CATALOG' }>
  ): void {
    this.lastCatalogCommand = { ...cmd };
    const favSet = new Set(this.system.favourites);
    const meta = getCatalogMeta(cmd.source, cmd.section, this.system.lang);
    const offset = Math.max(0, cmd.offset ?? 0);
    const limit = Math.max(1, Math.min(50, cmd.limit ?? 50));

    let items: VodCatalogItem[] = [];

    if (cmd.source === 'sweettv') {
      if (cmd.section === 'movies') {
        items = this.dataset.vodItems.filter((i) => i.kind === 'movie');
      } else if (cmd.section === 'series') {
        items = this.dataset.vodItems.filter((i) => i.kind === 'series');
      } else if (cmd.section === 'shows') {
        items = [...this.dataset.showItems];
      } else if (cmd.section === 'favourites') {
        items = [
          ...this.dataset.vodItems.filter((i) => favSet.has(`vod:${i.id}`)),
          ...this.dataset.showItems.filter((i) => favSet.has(`show:${i.id}`)),
        ];
      } else if (cmd.section === 'continue') {
        const allItems = [...this.dataset.vodItems, ...this.dataset.showItems];
        items = allItems.filter((item) => {
          if (this.system.resumePositions[`vod:${item.id}`]) return true;
          return Boolean(
            item.seasons?.some((s) =>
              s.episodes.some(
                (ep) => this.system.resumePositions[`vod:${item.id}:${ep.id}`]
              )
            )
          );
        });
      } else if (cmd.section === 'channels') {
        const catFilter = cmd.filter === 'live' ? 'main' : cmd.filter;
        const matchedChannels =
          catFilter && catFilter !== 'all'
            ? this.dataset.channels.filter((ch) =>
                ch.categories?.includes(catFilter)
              )
            : this.dataset.channels;
        items = matchedChannels.map((ch) => ({
          id: ch.id,
          kind: 'show_tv' as const,
          title: ch.title,
          subtitle: `${ch.number}`,
          posterUri: ch.logoUri,
          favourite: favSet.has(`ch:${ch.id}`),
        }));
      } else {
        items = [...this.dataset.vodItems, ...this.dataset.showItems];
      }

      if (
        cmd.section !== 'channels' &&
        cmd.filter &&
        cmd.filter !== 'all' &&
        cmd.filter !== 'sort'
      ) {
        items = items.filter((item) => {
          const genres = this.dataset.itemGenres[item.id] ?? [];
          return genres.includes(cmd.filter!) || item.kind === cmd.filter;
        });
      }
    } else {
      // YouTube catalog
      if (cmd.folderId && this.dataset.ytFolderChildren[cmd.folderId]) {
        items = [...this.dataset.ytFolderChildren[cmd.folderId]];
      } else if (cmd.section === 'search') {
        items = [...this.dataset.youtubeItems];
      } else {
        const ids =
          this.dataset.ytSectionIds[cmd.section] ??
          this.dataset.ytSectionIds.recommendations;
        const byId = new Map(this.dataset.youtubeItems.map((i) => [i.id, i]));
        items = ids
          .map((id) => byId.get(id))
          .filter((i): i is VodCatalogItem => Boolean(i));
      }

      const kindFilter =
        cmd.searchKind ??
        (cmd.filter && cmd.filter !== 'all' ? cmd.filter : undefined);
      if (kindFilter && kindFilter !== 'all') {
        items = items.filter((item) => {
          if (kindFilter === 'live') return Boolean(item.isLive);
          if (kindFilter === 'video') return item.kind === 'youtube_video';
          if (kindFilter === 'playlist') return item.kind === 'youtube_playlist';
          if (kindFilter === 'channel') return item.kind === 'youtube_channel';
          return true;
        });
      }
    }

    if (cmd.query && cmd.query.trim().length > 0) {
      const q = cmd.query.trim().toLowerCase();
      items = items.filter((item) =>
        [item.title, item.subtitle, item.description, item.channelTitle]
          .filter(Boolean)
          .some((field) => field!.toLowerCase().includes(q))
      );
    }

    const sorted = this.sortCatalogItems(items, cmd.sort);
    const paged = sorted.slice(offset, offset + limit).map((item) => {
      const favPrefix =
        cmd.source === 'youtube'
          ? 'yt:'
          : item.kind === 'show_tv' || item.kind === 'show_vod'
            ? 'show:'
            : 'vod:';
      return {
        ...item,
        favourite: favSet.has(`${favPrefix}${item.id}`) || item.favourite,
      };
    });

    this.emitEvent({
      type: 'CATALOG_SLICE',
      source: cmd.source,
      section: cmd.section,
      folderId: cmd.folderId,
      requestId: cmd.requestId,
      filter: cmd.filter ?? cmd.searchKind,
      sort: cmd.sort,
      query: cmd.query,
      stale: false,
      revalidating: false,
      fetchedAtMs: this.nowMs(),
      items: paged,
      total: sorted.length,
      offset,
      genres: meta.genres,
      sortModes: meta.sortModes,
      categories: meta.categories,
    });
  }

  private sortCatalogItems(
    items: VodCatalogItem[],
    sort?: string
  ): VodCatalogItem[] {
    const copy = [...items];
    if (sort === 'imdb') {
      return copy.sort((a, b) => (b.imdb ?? 0) - (a.imdb ?? 0));
    }
    if (sort === 'newest') {
      return copy.sort(
        (a, b) =>
          (b.publishedMs ?? b.year ?? 0) - (a.publishedMs ?? a.year ?? 0)
      );
    }
    if (sort === 'alpha') {
      return copy.sort((a, b) => a.title.localeCompare(b.title));
    }
    if (sort === 'popular') {
      return copy.sort(
        (a, b) =>
          (this.dataset.itemPopularity[b.id] ?? b.viewCount ?? 0) -
          (this.dataset.itemPopularity[a.id] ?? a.viewCount ?? 0)
      );
    }
    return copy;
  }

  private handleLoadVodDetail(
    cmd: Extract<ClientCommand, { type: 'LOAD_VOD_DETAIL' }>
  ): void {
    const pool =
      cmd.appId === 'youtube'
        ? [
            ...this.dataset.youtubeItems,
            ...Object.values(this.dataset.ytFolderChildren).flat(),
          ]
        : [...this.dataset.vodItems, ...this.dataset.showItems];

    const found = pool.find((item) => item.id === cmd.itemId);
    if (!found) {
      this.emitCommandError(
        cmd.txId,
        'STREAM_UNAVAILABLE',
        `Content item not found: ${cmd.itemId}`
      );
      return;
    }

    const favSet = new Set(this.system.favourites);
    const favPrefix =
      cmd.appId === 'youtube'
        ? 'yt:'
        : found.kind === 'show_tv' || found.kind === 'show_vod'
          ? 'show:'
          : 'vod:';

    const hydratedItem: VodCatalogItem = {
      ...found,
      favourite: favSet.has(`${favPrefix}${found.id}`) || found.favourite,
      seasons: found.seasons
        ? found.seasons.map((s) => ({
            ...s,
            episodes: s.episodes.map((ep) => ({ ...ep })),
          }))
        : [],
    };

    this.player.lastAckTxId = cmd.txId;
    this.emitEvent({
      type: 'VOD_DETAIL',
      txId: cmd.txId,
      appId: cmd.appId,
      item: hydratedItem,
      stale: false,
      revalidating: false,
      fetchedAtMs: this.nowMs(),
    });
  }

  private handleSendText(
    cmd: Extract<ClientCommand, { type: 'SEND_TEXT' }>
  ): void {
    if (typeof cmd.text !== 'string') {
      this.emitCommandError(
        cmd.txId,
        'INVALID_COMMAND',
        'Text input must be a string'
      );
      return;
    }

    const charCount = Array.from(cmd.text).length;
    if (charCount > MAX_SEND_TEXT_CHARS) {
      this.emitCommandError(
        cmd.txId,
        'INVALID_COMMAND',
        `Text input exceeds ${MAX_SEND_TEXT_CHARS} characters`
      );
      return;
    }

    if (containsSecretPattern(cmd.text)) {
      this.emitCommandError(
        cmd.txId,
        'INVALID_COMMAND',
        'Text input rejected by secret filter'
      );
      return;
    }

    this.player.lastAckTxId = cmd.txId;
    this.emitEvent({
      type: 'TEXT_INPUT',
      txId: cmd.txId,
      text: cmd.text,
      submit: Boolean(cmd.submit),
    });
  }

  private getOrBuildExtendedEpgByChannel(): Map<string, EpgProgram[]> {
    if (this.extendedEpgByChannel) {
      return this.extendedEpgByChannel;
    }

    const map = new Map<string, EpgProgram[]>();
    const minWindowMs = this.dataset.anchorMs - 8 * DAY_MS;
    const maxWindowMs = this.dataset.anchorMs + 4 * DAY_MS;

    for (const ch of this.dataset.channels) {
      const baseList = this.dataset.epgPrograms
        .filter((p) => p.channelId === ch.id)
        .map((p) => ({ ...p }))
        .sort((a, b) => a.startMs - b.startMs);

      const templates =
        baseList.length > 0
          ? baseList.slice(0, Math.min(6, baseList.length))
          : [
              {
                id: `tpl_${ch.id}`,
                channelId: ch.id,
                title: ch.title,
                subtitle: '',
                startMs: this.dataset.anchorMs,
                endMs: this.dataset.anchorMs + EPG_SLOT_MS,
                posterUri: ch.logoUri,
                canArchive: false,
              },
            ];

      let earliestStart =
        baseList.length > 0 ? baseList[0].startMs : this.dataset.anchorMs;
      let pastIdx = 0;
      const prepended: EpgProgram[] = [];
      while (earliestStart > minWindowMs) {
        const pStart = Math.max(minWindowMs, earliestStart - EPG_SLOT_MS);
        const tpl = templates[pastIdx % templates.length];
        prepended.push({
          id: `epg_${ch.id}_ext_past_${pastIdx}`,
          channelId: ch.id,
          title: tpl.title,
          subtitle: tpl.subtitle,
          startMs: pStart,
          endMs: earliestStart,
          posterUri: tpl.posterUri ?? ch.logoUri,
          canArchive: false,
        });
        earliestStart = pStart;
        pastIdx += 1;
      }
      prepended.reverse();

      let latestEnd =
        baseList.length > 0
          ? baseList[baseList.length - 1].endMs
          : this.dataset.anchorMs;
      let fwdIdx = 0;
      const appended: EpgProgram[] = [];
      while (latestEnd < maxWindowMs) {
        const pEnd = Math.min(maxWindowMs, latestEnd + EPG_SLOT_MS);
        const tpl = templates[fwdIdx % templates.length];
        appended.push({
          id: `epg_${ch.id}_ext_fwd_${fwdIdx}`,
          channelId: ch.id,
          title: tpl.title,
          subtitle: tpl.subtitle,
          startMs: latestEnd,
          endMs: pEnd,
          posterUri: tpl.posterUri ?? ch.logoUri,
          canArchive: false,
        });
        latestEnd = pEnd;
        fwdIdx += 1;
      }

      map.set(ch.id, [...prepended, ...baseList, ...appended]);
    }

    this.extendedEpgByChannel = map;
    return map;
  }

  private handleSubscribeEpg(
    cmd: Extract<ClientCommand, { type: 'SUBSCRIBE_EPG' }>
  ): void {
    const byChannel = this.getOrBuildExtendedEpgByChannel();
    const minSliceMs = this.dataset.anchorMs - 7 * DAY_MS - DAY_MS;
    const maxSliceMs = this.dataset.anchorMs + 3 * DAY_MS + DAY_MS;
    const fromMs = Math.max(cmd.fromMs, minSliceMs);
    const toMs = Math.min(cmd.toMs, maxSliceMs);

    for (const channelId of cmd.channelIds) {
      const channelPrograms = byChannel.get(channelId) ?? [];
      const programs =
        fromMs <= toMs
          ? channelPrograms
              .filter((p) => p.endMs >= fromMs && p.startMs <= toMs)
              .map((p) => ({ ...p }))
          : [];

      this.emitEvent({
        type: 'EPG_SLICE',
        channelId,
        programs,
        requestId: cmd.requestId,
        stale: false,
        revalidating: false,
        fetchedAtMs: this.nowMs(),
      });
    }
  }

  private handleCastControl(
    cmd: Extract<ClientCommand, { type: 'CAST_CONTROL' }>
  ): void {
    const now = this.nowMs();
    if (cmd.action === 'launch_webapp') {
      this.cast = {
        owner: 'webapp',
        appName: cmd.appName ?? 'netflix',
        sinceMs: now,
      };
    } else {
      this.cast = {
        owner: 'shell',
        sinceMs: now,
      };
    }
    this.player.lastAckTxId = cmd.txId;
    this.emitEvent({
      type: 'CAST_STATE',
      cast: cloneCast(this.cast),
    });
  }

  private handleMockSimulateCast(
    owner: CastOwner,
    appName?: 'netflix' | 'disney' | 'prime' | 'max'
  ): void {
    const now = this.nowMs();
    if (owner === 'airplay') {
      this.cast = {
        owner: 'airplay',
        deviceName: 'iPhone 15 Pro',
        pinCode: '4829',
        sinceMs: now,
      };
    } else if (owner === 'miracast') {
      this.cast = {
        owner: 'miracast',
        deviceName: 'Windows-PC',
        sinceMs: now,
      };
    } else if (owner === 'webapp') {
      this.cast = {
        owner: 'webapp',
        appName: appName ?? 'netflix',
        sinceMs: now,
      };
    } else if (owner === 'standby') {
      this.cast = {
        owner: 'standby',
        sinceMs: now,
      };
    } else {
      this.cast = {
        owner: 'shell',
        sinceMs: now,
      };
    }
    this.emitEvent({
      type: 'CAST_STATE',
      cast: cloneCast(this.cast),
    });
  }

  private handleCecControl(
    cmd: Extract<ClientCommand, { type: 'CEC_CONTROL' }>
  ): void {
    const now = this.nowMs();
    this.player.lastAckTxId = cmd.txId;
    if (cmd.action === 'standby') {
      this.system.cecState = 'standby';
      if (this.cast.owner === 'shell') {
        this.cast = { owner: 'standby', sinceMs: now };
        this.emitEvent({ type: 'CAST_STATE', cast: cloneCast(this.cast) });
      }
    } else {
      this.system.cecState = 'on';
      if (this.cast.owner === 'standby') {
        this.cast = { owner: 'shell', sinceMs: now };
        this.emitEvent({ type: 'CAST_STATE', cast: cloneCast(this.cast) });
      }
    }
    this.emitEvent({
      type: 'SYSTEM_STATE',
      system: cloneSystem(this.system),
    });
  }

  private handleOnboardingAction(
    cmd: Extract<ClientCommand, { type: 'ONBOARDING_ACTION' }>
  ): void {
    const now = this.nowMs();
    this.player.lastAckTxId = cmd.txId;

    // Never allow secret patterns from tickId or other inputs into onboarding state
    const safeTickId =
      cmd.tickId && !containsSecretPattern(cmd.tickId)
        ? cmd.tickId
        : undefined;

    if (cmd.action === 'sign_out') {
      if (cmd.service === 'sweettv') {
        this.system.sweettvSignedIn = false;
      } else if (cmd.service === 'youtube') {
        this.system.ytSignedIn = false;
      }
      this.emitEvent({
        type: 'SYSTEM_STATE',
        system: cloneSystem(this.system),
      });
      this.emitEvent({
        type: 'ONBOARDING_STATE',
        docs: this.onboardingDocs.map(cloneOnboardingDoc),
      });
      return;
    }

    let docIndex = this.onboardingDocs.findIndex(
      (d) => d.service === cmd.service && d.flow === cmd.flow
    );

    if (cmd.action === 'start' || docIndex === -1) {
      if (cmd.action === 'cancel') {
        this.emitEvent({
          type: 'ONBOARDING_STATE',
          docs: this.onboardingDocs.map(cloneOnboardingDoc),
        });
        return;
      }
      const nextRound =
        docIndex >= 0 ? (this.onboardingDocs[docIndex].round ?? 1) + 1 : 1;
      const created = createDemoOnboardingDoc(
        cmd.service,
        cmd.flow,
        now,
        this.system.lang,
        nextRound
      );
      if (docIndex >= 0) {
        this.onboardingDocs[docIndex] = created;
      } else {
        this.onboardingDocs.push(created);
        docIndex = this.onboardingDocs.length - 1;
      }
    }

    const doc = this.onboardingDocs[docIndex];
    let systemChanged = false;

    if (cmd.action === 'cancel') {
      doc.state = 'cancelled';
    } else if (cmd.action === 'renew') {
      const renewed = createDemoOnboardingDoc(
        cmd.service,
        cmd.flow,
        now,
        this.system.lang,
        (doc.round ?? 1) + 1
      );
      this.onboardingDocs[docIndex] = renewed;
    } else if (cmd.action === 'step_next') {
      const targetStep =
        cmd.step !== undefined ? Math.max(0, cmd.step) : doc.step + 1;
      if (targetStep >= doc.steps.length) {
        doc.step = doc.steps.length - 1;
        doc.state = 'done';
        if (doc.service === 'youtube' && doc.flow === 'signin') {
          this.system.ytSignedIn = true;
          systemChanged = true;
        } else if (doc.service === 'sweettv' && doc.flow === 'signin') {
          this.system.sweettvSignedIn = true;
          systemChanged = true;
        }
      } else {
        doc.step = targetStep;
        doc.state = 'active';
      }
      this.refreshOnboardingChips(doc);
    } else if (cmd.action === 'tick_toggle' && safeTickId && doc.items) {
      const item = doc.items.find((i) => i.id === safeTickId);
      if (item) {
        item.s = item.s === 'ok' ? 'wait' : 'ok';
      }
    } else if (cmd.action === 'keys_validated' && doc.flow === 'keys') {
      const allValid = Boolean(
        cmd.checks?.key && cmd.checks?.clientId && cmd.checks?.secret
      );
      if (doc.items) {
        for (const item of doc.items) {
          if (item.id === 'project' || item.id === 'api') {
            item.s = 'ok';
          } else if (item.id === 'oauth') {
            item.s = cmd.checks?.clientId && cmd.checks?.secret ? 'ok' : 'wait';
          } else if (item.id === 'save') {
            item.s = allValid ? 'ok' : 'wait';
          }
        }
      }
      doc.step = allValid ? doc.steps.length - 1 : Math.min(doc.step, 2);
      doc.state = allValid ? 'done' : 'active';
      this.refreshOnboardingChips(doc);
      if (allValid) {
        this.system.ytKeysConfigured = true;
        systemChanged = true;
      }
    }

    this.emitEvent({
      type: 'ONBOARDING_STATE',
      docs: this.onboardingDocs.map(cloneOnboardingDoc),
    });

    if (systemChanged) {
      this.emitEvent({
        type: 'SYSTEM_STATE',
        system: cloneSystem(this.system),
      });
    }
  }

  private refreshOnboardingChips(doc: OnboardingDoc): void {
    if (!doc.chips || doc.chips.length === 0) return;
    doc.chips = doc.chips.map((row) =>
      row.map((chip, idx) => {
        if (doc.state === 'done' || idx < doc.step) {
          return { ...chip, s: 'done' as const };
        }
        if (idx === doc.step) {
          return { ...chip, s: 'now' as const };
        }
        return { ...chip, s: 'todo' as const };
      })
    );
  }

  private handleSetSystemPref(
    cmd: Extract<ClientCommand, { type: 'SET_SYSTEM_PREF' }>
  ): void {
    this.player.lastAckTxId = cmd.txId;
    let playerAbrUpdated = false;
    let langChanged = false;

    if (cmd.lang && cmd.lang !== this.system.lang) {
      this.system.lang = cmd.lang;
      langChanged = true;
    }
    if (cmd.audioOut) {
      this.system.audioOut = cmd.audioOut;
    }
    if (cmd.qualityCap) {
      this.system.qualityCap = cmd.qualityCap;
      if (this.player.speed <= HIGH_SPEED_ABR_THRESHOLD) {
        this.player.abrCap = cmd.qualityCap;
        playerAbrUpdated = true;
      }
    }
    if (cmd.activeYtProfileId !== undefined) {
      this.system.activeYtProfileId = cmd.activeYtProfileId;
    }

    if (langChanged && this.onboardingDocs.length > 0) {
      const now = this.nowMs();
      this.onboardingDocs = this.onboardingDocs.map((prev) => {
        const fresh = createDemoOnboardingDoc(
          prev.service,
          prev.flow,
          now,
          this.system.lang,
          prev.round ?? 1
        );
        fresh.state = prev.state;
        fresh.step = Math.min(prev.step, Math.max(0, fresh.steps.length - 1));
        fresh.expiresMs = prev.expiresMs;
        if (prev.code !== undefined) {
          fresh.code = prev.code;
        }
        if (fresh.items && prev.items) {
          const statusById = new Map(prev.items.map((it) => [it.id, it.s]));
          fresh.items = fresh.items.map((it) => ({
            ...it,
            s: statusById.get(it.id) ?? it.s,
          }));
        }
        this.refreshOnboardingChips(fresh);
        return fresh;
      });
    }

    this.emitEvent({
      type: 'SYSTEM_STATE',
      system: cloneSystem(this.system),
    });

    if (langChanged && this.onboardingDocs.length > 0) {
      this.emitEvent({
        type: 'ONBOARDING_STATE',
        docs: this.onboardingDocs.map(cloneOnboardingDoc),
      });
    }

    if (langChanged && this.lastCatalogCommand) {
      this.handleLoadCatalog(this.lastCatalogCommand);
    }

    if (playerAbrUpdated) {
      this.emitPlayerState();
    }
  }

  private findContentItem(
    source: 'vod' | 'youtube',
    contentId: string,
    episodeId?: string
  ): {
    item: VodCatalogItem;
    episode?: NonNullable<VodCatalogItem['seasons']>[number]['episodes'][number];
  } | null {
    const pool =
      source === 'youtube'
        ? [
            ...this.dataset.youtubeItems,
            ...Object.values(this.dataset.ytFolderChildren).flat(),
          ]
        : [...this.dataset.vodItems, ...this.dataset.showItems];

    const direct = pool.find((item) => item.id === contentId);
    if (direct) {
      if (episodeId && direct.seasons) {
        for (const season of direct.seasons) {
          const ep = season.episodes.find((e) => e.id === episodeId);
          if (ep) {
            return { item: direct, episode: ep };
          }
        }
        return null;
      }
      return { item: direct };
    }

    // Also allow looking up directly by episode ID as contentId
    for (const item of pool) {
      if (!item.seasons) continue;
      for (const season of item.seasons) {
        const ep = season.episodes.find((e) => e.id === contentId);
        if (ep) {
          return { item, episode: ep };
        }
      }
    }

    return null;
  }

  private saveCurrentVodResumeIfNeeded(now: number): boolean {
    if (this.player.mode !== 'vod' || !this.player.contentId) {
      return false;
    }
    const durationMs = this.player.window.maxSeekMs;
    if (durationMs <= 0) {
      return false;
    }
    const prefix = this.player.sourceApp === 'youtube' ? 'youtube' : 'vod';
    const key = this.player.episodeId
      ? `${prefix}:${this.player.contentId}:${this.player.episodeId}`
      : `${prefix}:${this.player.contentId}`;
    this.system.resumePositions[key] = {
      positionMs: Math.round(this.player.positionMs),
      durationMs,
      updatedAtMs: now,
    };
    return true;
  }

  private syncInternal(emitOnTransition: boolean): boolean {
    const now = this.nowMs();
    const elapsed = Math.max(0, now - this.lastSyncMs);
    this.lastSyncMs = now;

    if (this.player.mode === 'idle') {
      this.player.serverTimeMs = now;
      return false;
    }

    let transitioned = false;

    if (this.player.mode === 'vod') {
      if (!this.player.paused && elapsed > 0) {
        const nextPos = Math.min(
          this.player.window.maxSeekMs,
          this.player.positionMs + elapsed * this.player.speed
        );
        this.player.positionMs = nextPos;
      }
      this.player.serverTimeMs = now;
      return false;
    }

    // Live or Archive
    const ch = this.dataset.channels.find((c) => c.id === this.player.channelId);
    const archiveHours = ch?.archiveHours ?? 0;
    const minSeekMs =
      archiveHours > 0 ? now - archiveHours * 3_600_000 : now;
    const liveEdgeMs = now;

    this.player.window = {
      minSeekMs,
      maxSeekMs: liveEdgeMs,
      seekable: archiveHours > 0,
    };

    if (this.player.mode === 'live') {
      if (!this.player.paused) {
        this.player.positionMs = liveEdgeMs;
      } else {
        this.player.positionMs = clamp(
          this.player.positionMs,
          minSeekMs,
          liveEdgeMs
        );
      }
    } else {
      // mode === 'archive'
      let nextPos = this.player.paused
        ? this.player.positionMs
        : this.player.positionMs + elapsed * this.player.speed;
      nextPos = Math.max(minSeekMs, nextPos);

      if (nextPos >= liveEdgeMs) {
        this.player.mode = 'live';
        this.player.positionMs = liveEdgeMs;
        this.player.speed = 1;
        this.player.abrCap = this.system.qualityCap;
        transitioned = true;
      } else {
        this.player.positionMs = nextPos;
      }
    }

    const { currentProgram } = findProgramsAtPosition(
      this.dataset.epgPrograms,
      this.player.channelId,
      this.player.positionMs
    );
    const nextProgramId = currentProgram?.id ?? null;
    const nextTitle = currentProgram?.title ?? ch?.title ?? this.player.title;
    const nextPoster =
      currentProgram?.posterUri ?? ch?.logoUri ?? this.player.posterUri;

    if (
      nextProgramId !== this.player.programId ||
      nextTitle !== this.player.title
    ) {
      this.player.programId = nextProgramId;
      this.player.title = nextTitle;
      this.player.posterUri = nextPoster;
      transitioned = true;
    }

    this.player.serverTimeMs = now;

    if (transitioned && emitOnTransition) {
      this.emitPlayerState();
      return true;
    }
    return false;
  }

  private setConnectionState(state: TransportConnectionState): void {
    if (this.connectionState === state) return;
    this.connectionState = state;
    for (const listener of this.connectionListeners) {
      listener(state);
    }
  }

  private emitPlayerState(): void {
    this.emitEvent({
      type: 'PLAYER_STATE',
      player: clonePlayer(this.player),
    });
  }

  private emitCommandError(
    txId: number,
    code: CommandErrorCode,
    message: string
  ): void {
    this.emitEvent({
      type: 'COMMAND_ERROR',
      txId,
      code,
      message,
    });
  }

  private emitEvent(event: CoreEvent): void {
    for (const listener of this.eventListeners) {
      listener(event);
    }
  }

  private emitKeyInput(key: NavigationKey, repeat: boolean): void {
    const evt = { type: 'KEY_INPUT' as const, key, repeat };
    for (const listener of this.keyListeners) {
      listener(evt);
    }
  }

  private notifyPointerListeners(): void {
    const snapshot = this.getPointerState();
    for (const listener of this.pointerListeners) {
      listener(snapshot);
    }
  }
}
