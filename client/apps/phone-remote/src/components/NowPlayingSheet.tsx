import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  formatClockTime,
  formatDurationMs,
  resolveCacheUri,
  resolveTimelineState,
  t,
  type ChannelSummary,
  type ClientCommand,
  type EpgProgram,
  type LocaleCode,
  type NavigationKey,
  type PlaybackSpeed,
  type PlayerSnapshot,
} from '@tvos/protocol';
import {
  FINE_SCRUB_THRESHOLD_PX,
  SEEK_COALESCE_WINDOW_MS,
  formatSeekDeltaBadge,
  pickScrubReleasePosition,
  type ScrubSample,
} from '../utils.js';
import {
  SvgIcon,
  getVectorFallbackArtUri,
  isFallbackArtUri,
} from './SvgIcon.js';

export interface NowPlayingSheetProps {
  locale: LocaleCode;
  player: PlayerSnapshot;
  receivedAtMs: number;
  hasPendingTx: boolean;
  channels: readonly ChannelSummary[];
  channelPrograms: readonly EpgProgram[];
  baseHttpUrl?: string;
  isOpen: boolean;
  onOpenChange: (open: boolean) => void;
  onSendCommand: (
    cmd:
      | Omit<Extract<ClientCommand, { type: 'SEEK_TO' }>, 'txId'>
      | Omit<Extract<ClientCommand, { type: 'SET_PAUSED' }>, 'txId'>
      | Omit<Extract<ClientCommand, { type: 'SET_SPEED' }>, 'txId'>
      | Omit<Extract<ClientCommand, { type: 'STEP_PROGRAM' }>, 'txId'>
      | Omit<Extract<ClientCommand, { type: 'STOP_PLAYBACK' }>, 'txId'>
      | Omit<Extract<ClientCommand, { type: 'SET_VOLUME' }>, 'txId'>
  ) => void;
  onSendKey: (key: NavigationKey) => void;
}

const SPEEDS: readonly PlaybackSpeed[] = [1, 1.25, 1.5, 2];

export const NowPlayingSheet: React.FC<NowPlayingSheetProps> = ({
  locale,
  player,
  receivedAtMs,
  hasPendingTx,
  channels,
  channelPrograms,
  baseHttpUrl,
  isOpen,
  onOpenChange,
  onSendCommand,
  onSendKey,
}) => {
  const [nowMs, setNowMs] = useState<number>(() => Date.now());
  const [showInfoBox, setShowInfoBox] = useState(false);
  const [showPlayerMenu, setShowPlayerMenu] = useState(false);

  // Scrubber drag state
  const railRef = useRef<HTMLDivElement | null>(null);
  const [dragState, setDragState] = useState<{
    active: boolean;
    fineMode: boolean;
    previewPosMs: number;
  }>({ active: false, fineMode: false, previewPosMs: 0 });
  const dragMetaRef = useRef<{
    pointerId: number;
    startX: number;
    startY: number;
    startPosMs: number;
    minMs: number;
    maxMs: number;
    railWidth: number;
    samples: ScrubSample[];
  } | null>(null);

  // 0.6s tap coalescing state
  const [coalescedDeltaMs, setCoalescedDeltaMs] = useState<number>(0);
  const coalesceBasePosRef = useRef<number | null>(null);
  const coalesceDeltaRef = useRef<number>(0);
  const coalesceTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  const isIdle = player.mode === 'idle';
  const isVod = player.mode === 'vod';
  const isSeekable = !isIdle && player.window.seekable;

  // 60 FPS client timeline interpolation while actively playing
  useEffect(() => {
    setNowMs(Date.now());
    if (isIdle || player.paused) {
      return;
    }
    let rafId: number | null = null;
    let intervalId: ReturnType<typeof setInterval> | null = null;

    if (typeof requestAnimationFrame === 'function') {
      const tick = () => {
        setNowMs(Date.now());
        rafId = requestAnimationFrame(tick);
      };
      rafId = requestAnimationFrame(tick);
    } else {
      intervalId = setInterval(() => setNowMs(Date.now()), 50);
    }

    return () => {
      if (rafId !== null && typeof cancelAnimationFrame === 'function') {
        cancelAnimationFrame(rafId);
      }
      if (intervalId !== null) {
        clearInterval(intervalId);
      }
    };
  }, [isIdle, player.paused, player.positionMs, player.speed, receivedAtMs]);

  // Clear coalesced timer on unmount or media switch
  const clearCoalesce = useCallback(() => {
    if (coalesceTimerRef.current !== null) {
      clearTimeout(coalesceTimerRef.current);
      coalesceTimerRef.current = null;
    }
    coalesceBasePosRef.current = null;
    coalesceDeltaRef.current = 0;
    setCoalescedDeltaMs(0);
  }, []);

  useEffect(() => {
    clearCoalesce();
  }, [player.channelId, player.contentId, player.episodeId, clearCoalesce]);

  useEffect(() => () => clearCoalesce(), [clearCoalesce]);

  const timeline = useMemo(
    () => resolveTimelineState(player, receivedAtMs, nowMs, channelPrograms),
    [player, receivedAtMs, nowMs, channelPrograms]
  );

  const channel = useMemo(
    () => channels.find((c) => c.id === player.channelId) ?? null,
    [channels, player.channelId]
  );

  const minBoundMs = isVod ? 0 : Math.min(player.window.minSeekMs, timeline.liveEdgeMs);
  const maxBoundMs = isVod ? Math.max(0, player.window.maxSeekMs) : timeline.liveEdgeMs;
  const effectiveWindowMinMs =
    !isVod && !isIdle && !isSeekable && timeline.currentProgram
      ? timeline.currentProgram.startMs
      : minBoundMs;
  const effectiveWindowMaxMs =
    !isVod && !isIdle && !isSeekable && timeline.currentProgram
      ? timeline.currentProgram.endMs
      : maxBoundMs;

  const displayPosMs = dragState.active
    ? dragState.previewPosMs
    : coalesceBasePosRef.current !== null
      ? Math.max(
          minBoundMs,
          Math.min(maxBoundMs, coalesceBasePosRef.current + coalescedDeltaMs)
        )
      : timeline.positionMs;

  const spanMs = Math.max(1, effectiveWindowMaxMs - effectiveWindowMinMs);
  const trackFraction = isIdle
    ? 0
    : Math.max(0, Math.min(1, (displayPosMs - effectiveWindowMinMs) / spanMs));

  const compactProgress = isIdle ? 0 : timeline.progressFraction;

  // Gold EPG boundary ticks strictly inside (effectiveWindowMinMs, effectiveWindowMaxMs),
  // spaced by >= 3% horizontally and capped at 12 ticks so dense 7-day feeds never form a solid comb
  const epgBoundaryTicks = useMemo(() => {
    if (isVod || isIdle || !isSeekable || spanMs <= 1) return [];
    const boundaryMap = new Map<number, string>();
    for (const prog of channelPrograms) {
      for (const edge of [prog.startMs, prog.endMs]) {
        if (edge > effectiveWindowMinMs && edge < effectiveWindowMaxMs && !boundaryMap.has(edge)) {
          boundaryMap.set(edge, prog.title);
        }
      }
    }
    const sorted = Array.from(boundaryMap.entries()).sort((a, b) => a[0] - b[0]);
    const candidates = sorted
      .map(([edge, title]) => ({
        edge,
        title,
        pct: ((edge - effectiveWindowMinMs) / spanMs) * 100,
      }))
      .filter((c) => c.pct > 1.5 && c.pct < 98.5);

    const maxTicks = 12;
    const minSeparationPct = candidates.length > maxTicks ? Math.max(3, 92 / maxTicks) : 3;
    const ticks: Array<{ key: string; pct: number; title: string }> = [];
    let lastPct = -Infinity;

    for (const cand of candidates) {
      if (cand.pct - lastPct >= minSeparationPct) {
        ticks.push({
          key: `tick_${cand.edge}`,
          pct: cand.pct,
          title: cand.title,
        });
        lastPct = cand.pct;
        if (ticks.length >= maxTicks) break;
      }
    }
    return ticks;
  }, [isVod, isIdle, isSeekable, spanMs, channelPrograms, effectiveWindowMinMs, effectiveWindowMaxMs]);

  const flushCoalescedSeek = useCallback(() => {
    if (coalesceBasePosRef.current === null) return;
    const target = Math.max(
      minBoundMs,
      Math.min(maxBoundMs, coalesceBasePosRef.current + coalesceDeltaRef.current)
    );
    clearCoalesce();
    onSendCommand({ type: 'SEEK_TO', targetMs: Math.round(target) });
  }, [minBoundMs, maxBoundMs, clearCoalesce, onSendCommand]);

  const queueCoalescedJump = useCallback(
    (deltaMs: number) => {
      if (!isSeekable) return;
      if (coalesceBasePosRef.current === null) {
        coalesceBasePosRef.current = timeline.positionMs;
        coalesceDeltaRef.current = 0;
      }
      const nextDelta = coalesceDeltaRef.current + deltaMs;
      const clampedTarget = Math.max(
        minBoundMs,
        Math.min(maxBoundMs, coalesceBasePosRef.current + nextDelta)
      );
      coalesceDeltaRef.current = clampedTarget - coalesceBasePosRef.current;
      setCoalescedDeltaMs(coalesceDeltaRef.current);

      if (coalesceTimerRef.current !== null) {
        clearTimeout(coalesceTimerRef.current);
      }
      coalesceTimerRef.current = setTimeout(() => {
        flushCoalescedSeek();
      }, SEEK_COALESCE_WINDOW_MS);
    },
    [isSeekable, timeline.positionMs, minBoundMs, maxBoundMs, flushCoalescedSeek]
  );

  // Scrubber pointer handlers with vertical |dy| > 36px Fine scrub x10 & 80ms pre-lift buffer
  const handleScrubPointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!isSeekable) return;
    const rect = railRef.current?.getBoundingClientRect();
    const width = rect && rect.width > 0 ? rect.width : 300;
    const relX = rect ? Math.max(0, Math.min(width, e.clientX - rect.left)) : width / 2;
    const initialTarget = minBoundMs + (relX / width) * spanMs;

    try {
      e.currentTarget.setPointerCapture(e.pointerId);
    } catch {
      // jsdom does not implement setPointerCapture
    }

    const now = Date.now();
    dragMetaRef.current = {
      pointerId: e.pointerId,
      startX: e.clientX,
      startY: e.clientY,
      startPosMs: initialTarget,
      minMs: minBoundMs,
      maxMs: maxBoundMs,
      railWidth: width,
      samples: [{ timeMs: now, positionMs: initialTarget }],
    };
    setDragState({
      active: true,
      fineMode: false,
      previewPosMs: initialTarget,
    });
  };

  const handleScrubPointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    const meta = dragMetaRef.current;
    if (!meta || meta.pointerId !== e.pointerId) return;

    const dx = e.clientX - meta.startX;
    const dy = e.clientY - meta.startY;
    const fineMode = Math.abs(dy) > FINE_SCRUB_THRESHOLD_PX;
    const factor = fineMode ? 0.1 : 1;
    const deltaMs = (dx / Math.max(1, meta.railWidth)) * (meta.maxMs - meta.minMs) * factor;
    const nextPos = Math.max(
      meta.minMs,
      Math.min(meta.maxMs, meta.startPosMs + deltaMs)
    );

    const now = Date.now();
    meta.samples.push({ timeMs: now, positionMs: nextPos });
    if (meta.samples.length > 64) {
      meta.samples.shift();
    }

    setDragState({
      active: true,
      fineMode,
      previewPosMs: nextPos,
    });
  };

  const handleScrubPointerEnd = (e: React.PointerEvent<HTMLDivElement>) => {
    const meta = dragMetaRef.current;
    if (!meta || meta.pointerId !== e.pointerId) return;
    const now = Date.now();
    const targetPos = pickScrubReleasePosition(
      meta.samples,
      now,
      dragState.previewPosMs
    );
    dragMetaRef.current = null;
    setDragState({ active: false, fineMode: false, previewPosMs: 0 });
    clearCoalesce();
    onSendCommand({ type: 'SEEK_TO', targetMs: Math.round(targetPos) });
  };

  const titleText =
    timeline.currentProgram?.title ??
    player.title ??
    channel?.title ??
    t(locale, 'player.statusIdle');

  const sourceLabel =
    player.sourceApp === 'youtube'
      ? t(locale, 'youtube.title')
      : t(locale, 'sweettv.title');

  const lagMs = Math.max(0, maxBoundMs - displayPosMs);
  const lagText =
    !isVod && !isIdle && lagMs > 3000
      ? t(locale, 'player.behindLive', { lag: formatDurationMs(lagMs) })
      : !isVod && !isIdle
        ? t(locale, 'player.modeLive')
        : null;

  const metaParts: string[] = [];
  if (!isIdle) {
    metaParts.push(titleText);
    if (channel) metaParts.push(channel.title);
    if (!isVod) {
      metaParts.push(formatClockTime(displayPosMs));
      if (lagText) metaParts.push(lagText);
    } else {
      metaParts.push(formatDurationMs(displayPosMs));
      if (maxBoundMs > 0) metaParts.push(formatDurationMs(maxBoundMs));
    }
    metaParts.push(sourceLabel);
  }

  const formatBoundaryDateClock = (ms: number): string => {
    const d = new Date(ms);
    const day = String(d.getDate()).padStart(2, '0');
    const mon = String(d.getMonth() + 1).padStart(2, '0');
    return `${day}.${mon} ${formatClockTime(ms)}`;
  };

  const isMultiDayWindow = !isVod && !isIdle && effectiveWindowMaxMs - effectiveWindowMinMs >= 86_400_000;
  const startLabel = isIdle
    ? '--:--'
    : isVod
      ? '0:00'
      : isMultiDayWindow
        ? formatBoundaryDateClock(effectiveWindowMinMs)
        : formatClockTime(effectiveWindowMinMs);

  const endLabel = isIdle
    ? '--:--'
    : isVod
      ? formatDurationMs(effectiveWindowMaxMs)
      : formatClockTime(effectiveWindowMaxMs);

  const centerTimeLabel = isIdle
    ? t(locale, 'player.statusIdle')
    : dragState.fineMode
      ? t(locale, 'player.fineScrub')
      : isVod
        ? `${formatDurationMs(displayPosMs)} / ${formatDurationMs(maxBoundMs)}`
        : lagText && lagMs > 3000
          ? `${formatClockTime(displayPosMs)} · ${lagText}`
          : `${formatClockTime(displayPosMs)} · ${t(locale, 'player.modeLive')}`;

  const fallbackArtKind =
    player.sourceApp === 'youtube'
      ? 'video-stream'
      : player.mode === 'idle'
        ? 'media-stick'
        : 'live-tv';
  const rawArtUri = !isFallbackArtUri(player.posterUri)
    ? player.posterUri!
    : !isFallbackArtUri(channel?.logoUri)
      ? channel!.logoUri
      : null;
  const posterSrc = rawArtUri
    ? resolveCacheUri(rawArtUri, baseHttpUrl)
    : getVectorFallbackArtUri(fallbackArtKind, 64);

  const handleArtError = (e: React.SyntheticEvent<HTMLImageElement>) => {
    const img = e.currentTarget;
    if (img.dataset.fallbackApplied === '1') return;
    img.dataset.fallbackApplied = '1';
    img.src = getVectorFallbackArtUri(fallbackArtKind, 64);
  };

  const volume = player.volume ?? 65;
  const muted = Boolean(player.muted);
  const effectiveSpeed = timeline.effectiveSpeed;
  const showAbrNotice = effectiveSpeed > 1.25 || player.abrCap === '720p';

  const jumpMinusDelta = isVod ? -10_000 : -15_000;
  const jumpMinusLabel = isVod
    ? t(locale, 'player.jumpMinus10')
    : t(locale, 'player.jumpMinus15');
  const jumpPlusDelta = isVod ? 30_000 : 60_000;
  const jumpPlusLabel = isVod
    ? t(locale, 'player.jumpPlus30')
    : t(locale, 'player.jumpPlus1m');

  return (
    <>
      {/* Compact Frosted Now Playing & Timeshift Card */}
      <div
        className="pr-nowbar"
        role="button"
        tabIndex={0}
        aria-label={titleText}
        data-testid="compact-nowbar"
        onClick={() => onOpenChange(true)}
        onKeyDown={(e) => {
          if (e.key === 'Enter' || e.key === ' ') {
            e.preventDefault();
            onOpenChange(true);
          }
        }}
      >
        <div className="pr-nowbar__top">
          <img
            className="pr-nowbar__thumb"
            src={posterSrc}
            alt={titleText}
            onError={handleArtError}
          />
          <div className="pr-nowbar__body">
            <div className="pr-nowbar__eyebrow">
              {!isIdle && !isVod
                ? `Now Playing · ${lagMs > 3000 ? lagText : t(locale, 'player.modeLive')}`
                : isVod
                  ? sourceLabel
                  : t(locale, 'player.statusIdle')}
            </div>
            <div className="pr-nowbar__title">{titleText}</div>
          </div>

          <div className="pr-nowbar__actions">
            {isSeekable && (
              <button
                type="button"
                className="pr-nowbar__pill"
                data-testid="compact-seek-back"
                onClick={(e) => {
                  e.stopPropagation();
                  queueCoalescedJump(jumpMinusDelta);
                }}
              >
                {jumpMinusLabel}
              </button>
            )}
            {!isIdle && !isVod && (
              <button
                type="button"
                className="pr-nowbar__pill pr-nowbar__pill--live"
                data-testid="compact-go-live"
                onClick={(e) => {
                  e.stopPropagation();
                  clearCoalesce();
                  onSendCommand({
                    type: 'SEEK_TO',
                    targetMs: Math.round(Date.now()),
                  });
                }}
              >
                {t(locale, 'player.modeLive')}
              </button>
            )}
            <button
              type="button"
              className="pr-nowbar__playbtn"
              data-testid="compact-play-pause"
              disabled={isIdle}
              aria-label={
                player.paused ? t(locale, 'player.play') : t(locale, 'player.pause')
              }
              onClick={(e) => {
                e.stopPropagation();
                flushCoalescedSeek();
                onSendCommand({ type: 'SET_PAUSED', paused: !player.paused });
              }}
            >
              <SvgIcon name={player.paused || isIdle ? 'play' : 'pause'} size={18} />
            </button>
          </div>
        </div>

        <div className="pr-nowbar__scrubber">
          <span className="pr-nowbar__time">{startLabel}</span>
          <div className="pr-nowbar__track">
            <div
              className="pr-nowbar__fill"
              style={{ width: `${Math.round(compactProgress * 100)}%` }}
            />
          </div>
          <span className="pr-nowbar__time">{endLabel}</span>
        </div>
      </div>

      {/* Full Now-Playing Drawer Sheet */}
      {isOpen && (
        <div
          className="pr-sheet-backdrop"
          data-testid="now-playing-backdrop"
          onClick={() => onOpenChange(false)}
        >
          <section
            className="pr-sheet"
            role="dialog"
            aria-modal="true"
            aria-label={titleText}
            data-testid="now-playing-sheet"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="pr-sheet__handle" />

            {/* 1. Artwork, Title & Single Metadata Line */}
            <div className="pr-sheet__head pr-sheet__head--media">
              <img
                className="pr-sheet__art"
                src={posterSrc}
                alt={titleText}
                onError={handleArtError}
              />
              <div className="pr-sheet__head-text">
                <h2 className="pr-sheet__title" data-testid="sheet-title">
                  {titleText}
                </h2>
                <p className="pr-sheet__meta" data-testid="sheet-meta">
                  {metaParts.join(' · ') || t(locale, 'player.statusIdle')}
                </p>
              </div>
              {hasPendingTx && (
                <span className="pr-tx-sync-pill" data-testid="optimistic-pending">
                  <SvgIcon name="clock" size={13} />
                </span>
              )}
            </div>

            {/* 2. Wall-Clock Timeline & Fine Scrubber */}
            <div className="pr-scrubber">
              <div className="pr-scrubber__times">
                <span className="pr-scrubber__edge" data-testid="scrubber-start-label">{startLabel}</span>
                <span
                  className={
                    dragState.fineMode
                      ? 'pr-scrubber__center pr-scrubber__center--fine'
                      : 'pr-scrubber__center'
                  }
                  data-testid="scrubber-center-label"
                >
                  {centerTimeLabel}
                </span>
                <span className="pr-scrubber__edge" data-testid="scrubber-end-label">{endLabel}</span>
              </div>

              <div
                ref={railRef}
                className={`pr-scrubber__rail ${!isSeekable ? 'pr-scrubber__rail--disabled' : ''}`}
                role="slider"
                aria-label={t(locale, 'player.speed')}
                aria-valuemin={Math.round(minBoundMs)}
                aria-valuemax={Math.round(maxBoundMs)}
                aria-valuenow={Math.round(displayPosMs)}
                data-testid="scrubber-rail"
                onPointerDown={handleScrubPointerDown}
                onPointerMove={handleScrubPointerMove}
                onPointerUp={handleScrubPointerEnd}
                onPointerCancel={handleScrubPointerEnd}
              >
                <div className="pr-scrubber__track" />
                <div
                  className="pr-scrubber__fill"
                  style={{ width: `${trackFraction * 100}%` }}
                />
                {epgBoundaryTicks.map((tick) => (
                  <span
                    key={tick.key}
                    className="pr-scrubber__tick"
                    style={{ left: `${tick.pct}%` }}
                    title={tick.title}
                    data-testid="epg-boundary-tick"
                  />
                ))}
                {!isVod && !isIdle && (
                  <span
                    className="pr-scrubber__live-marker"
                    title={t(locale, 'player.modeLive')}
                  />
                )}
                <div
                  className={`pr-scrubber__knob ${dragState.fineMode ? 'pr-scrubber__knob--fine' : ''}`}
                  style={{ left: `${trackFraction * 100}%` }}
                />
              </div>

              {timeline.nextProgram && (
                <div className="pr-scrubber__next" data-testid="next-program-line">
                  {t(locale, 'player.nextAt', {
                    time: formatClockTime(timeline.nextProgram.startMs),
                    title: timeline.nextProgram.title,
                  })}
                </div>
              )}
            </div>

            {/* 3. 5-Button Transport Cluster */}
            <div className="pr-transport-wrap">
              {coalescedDeltaMs !== 0 && (
                <div className="pr-coalesce-badge" data-testid="coalesced-seek-badge">
                  {formatSeekDeltaBadge(coalescedDeltaMs, locale)}
                </div>
              )}
              <div className="pr-transport">
                <button
                  type="button"
                  className="pr-pill-circle"
                  disabled={!isSeekable}
                  data-testid="seek-back-btn"
                  onClick={() => queueCoalescedJump(jumpMinusDelta)}
                >
                  {jumpMinusLabel}
                </button>
                <button
                  type="button"
                  className="pr-pill-step"
                  disabled={isIdle}
                  data-testid="step-prev-btn"
                  onClick={() => {
                    clearCoalesce();
                    onSendCommand({ type: 'STEP_PROGRAM', direction: 'prev' });
                  }}
                >
                  <SvgIcon name="chevron-left" size={16} />
                  <span>{t(locale, 'player.prev')}</span>
                </button>
                <button
                  type="button"
                  className="pr-play-main"
                  disabled={isIdle}
                  data-testid="sheet-play-pause"
                  aria-label={
                    player.paused
                      ? t(locale, 'player.play')
                      : t(locale, 'player.pause')
                  }
                  onClick={() => {
                    flushCoalescedSeek();
                    onSendCommand({ type: 'SET_PAUSED', paused: !player.paused });
                  }}
                >
                  <SvgIcon name={player.paused || isIdle ? 'play' : 'pause'} size={24} />
                </button>
                <button
                  type="button"
                  className="pr-pill-step"
                  disabled={isIdle}
                  data-testid="step-next-btn"
                  onClick={() => {
                    clearCoalesce();
                    onSendCommand({ type: 'STEP_PROGRAM', direction: 'next' });
                  }}
                >
                  <SvgIcon name="chevron-right" size={16} />
                  <span>{t(locale, 'player.next')}</span>
                </button>
                <button
                  type="button"
                  className="pr-pill-circle"
                  disabled={!isSeekable}
                  data-testid="seek-fwd-btn"
                  onClick={() => queueCoalescedJump(jumpPlusDelta)}
                >
                  {jumpPlusLabel}
                </button>
              </div>
            </div>

            {/* 4. Quick Jumps & Speed Segmented Pills */}
            <div className="pr-quick-row">
              <button
                type="button"
                className="pr-pill-btn"
                disabled={!isSeekable}
                data-testid="from-start-btn"
                onClick={() => {
                  clearCoalesce();
                  const target =
                    !isVod && timeline.currentProgram
                      ? Math.max(minBoundMs, timeline.currentProgram.startMs)
                      : minBoundMs;
                  onSendCommand({ type: 'SEEK_TO', targetMs: Math.round(target) });
                }}
              >
                <SvgIcon name="replay" size={15} />
                <span>{t(locale, 'player.fromStart')}</span>
              </button>
              <button
                type="button"
                className="pr-pill-btn"
                disabled={!isSeekable}
                data-testid="jump-plus-3m-btn"
                onClick={() => queueCoalescedJump(180_000)}
              >
                {t(locale, 'player.jumpPlus3m')}
              </button>
              {!isVod && (
                <button
                  type="button"
                  className={`pr-pill-btn ${
                    timeline.effectiveMode === 'archive' || lagMs > 3000
                      ? 'pr-pill-btn--live-cta'
                      : 'pr-pill-btn--active'
                  }`}
                  disabled={isIdle}
                  data-testid="go-live-btn"
                  onClick={() => {
                    clearCoalesce();
                    onSendCommand({
                      type: 'SEEK_TO',
                      targetMs: Math.round(Date.now()),
                    });
                  }}
                >
                  <span className="pr-live-dot" aria-hidden="true" />
                  <span>{t(locale, 'player.toLive')}</span>
                </button>
              )}
            </div>

            <div className="pr-speed-row">
              <div className="pr-speed-group" role="group" aria-label={t(locale, 'player.speed')}>
                {SPEEDS.map((spd) => (
                  <button
                    key={spd}
                    type="button"
                    disabled={!isSeekable}
                    data-testid={`speed-btn-${spd}`}
                    className={`pr-speed-btn ${
                      effectiveSpeed === spd ? 'pr-speed-btn--active' : ''
                    }`}
                    onClick={() => onSendCommand({ type: 'SET_SPEED', speed: spd })}
                  >
                    {spd}x
                  </button>
                ))}
              </div>
              {showAbrNotice && !isIdle && (
                <span className="pr-abr-badge" data-testid="abr-720-badge">
                  {t(locale, 'player.abr720Notice')}
                </span>
              )}
            </div>

            {/* 5. Volume Cluster */}
            <div className="pr-volume-row">
              <button
                type="button"
                className="pr-vol-btn"
                data-testid="vol-down-btn"
                aria-label={`${t(locale, 'player.volume')} -`}
                onClick={() => onSendCommand({ type: 'SET_VOLUME', delta: -10 })}
              >
                <SvgIcon name="volume-down" size={18} />
              </button>
              <input
                type="range"
                min={0}
                max={100}
                value={muted ? 0 : volume}
                className="pr-vol-slider"
                data-testid="vol-slider"
                aria-label={t(locale, 'player.volume')}
                onChange={(e) =>
                  onSendCommand({
                    type: 'SET_VOLUME',
                    volume: Number(e.target.value),
                    muted: false,
                  })
                }
              />
              <button
                type="button"
                className="pr-vol-btn"
                data-testid="vol-up-btn"
                aria-label={`${t(locale, 'player.volume')} +`}
                onClick={() => onSendCommand({ type: 'SET_VOLUME', delta: 10 })}
              >
                <SvgIcon name="volume-up" size={18} />
              </button>
              <button
                type="button"
                className={`pr-vol-btn ${muted ? 'pr-vol-btn--muted' : ''}`}
                data-testid="vol-mute-btn"
                aria-pressed={muted}
                aria-label={
                  muted ? t(locale, 'player.unmute') : t(locale, 'player.mute')
                }
                onClick={() => onSendCommand({ type: 'SET_VOLUME', muted: !muted })}
              >
                <SvgIcon name="mute" size={18} />
              </button>
            </div>

            {/* Inline Player Menu / Info Drawer */}
            {showPlayerMenu && (
              <div className="pr-inline-card" data-testid="player-menu-card">
                <div className="pr-inline-card__title">
                  {t(locale, 'player.playerMenu')}
                </div>
                <div className="pr-inline-card__actions">
                  <button
                    type="button"
                    className="pr-pill-btn"
                    onClick={() => {
                      onSendKey('MENU');
                      setShowPlayerMenu(false);
                    }}
                  >
                    {t(locale, 'common.menu')}
                  </button>
                  <button
                    type="button"
                    className="pr-pill-btn"
                    onClick={() => {
                      onSendCommand({ type: 'SET_SPEED', speed: 1 });
                      setShowPlayerMenu(false);
                    }}
                  >
                    1x {t(locale, 'player.speed')}
                  </button>
                </div>
              </div>
            )}

            {showInfoBox && (
              <div className="pr-inline-card" data-testid="player-info-card">
                <div className="pr-inline-card__title">{titleText}</div>
                <div className="pr-inline-card__sub">
                  {timeline.currentProgram?.subtitle ??
                    (channel
                      ? `${channel.title} · ${channel.archiveHours}h`
                      : sourceLabel)}
                </div>
              </div>
            )}

            {/* 6. Action Pills */}
            <div className="pr-actions-grid">
              <button
                type="button"
                className="pr-action-pill"
                data-testid="player-menu-btn"
                onClick={() => {
                  setShowPlayerMenu((v) => !v);
                  setShowInfoBox(false);
                }}
              >
                {t(locale, 'player.playerMenu')}
              </button>
              <button
                type="button"
                className="pr-action-pill"
                data-testid="player-info-btn"
                onClick={() => {
                  setShowInfoBox((v) => !v);
                  setShowPlayerMenu(false);
                  onSendKey('INFO');
                }}
              >
                {t(locale, 'common.info')}
              </button>
            </div>

            <button
              type="button"
              className="pr-action-pill pr-action-pill--full"
              disabled={isIdle}
              data-testid="player-stop-btn"
              onClick={() => {
                clearCoalesce();
                onSendCommand({ type: 'STOP_PLAYBACK' });
                onOpenChange(false);
              }}
            >
              {t(locale, 'player.stop')}
            </button>

            <button
              type="button"
              className="pr-action-pill pr-action-pill--full pr-action-pill--close"
              data-testid="player-close-btn"
              onClick={() => onOpenChange(false)}
            >
              {t(locale, 'common.close')}
            </button>
          </section>
        </div>
      )}
    </>
  );
};
