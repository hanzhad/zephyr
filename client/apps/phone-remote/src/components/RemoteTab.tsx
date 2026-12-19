import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  t,
  type ChannelSummary,
  type LocaleCode,
  type NavigationKey,
  type PlayerSnapshot,
  type PreviewFrame,
  type TouchDeltaFrame,
} from '@tvos/protocol';
import { CSS_COLORS } from '@tvos/ui-kit/tokens';
import {
  getLocalizedChannelTabs,
  getLocalizedSectionLabel,
  jpegBytesToUrl,
  resolvePhoneImageUrl,
} from '../utils.js';
import type { WatchContextState } from './WatchTab.js';
import {
  BrandMarkSvg,
  SvgIcon,
  getVectorFallbackArtUri,
  isFallbackArtUri,
} from './SvgIcon.js';

export interface RemoteTabProps {
  locale: LocaleCode;
  player: PlayerSnapshot;
  channels?: readonly ChannelSummary[];
  favourites?: readonly string[];
  previewEnabled: boolean;
  previewFrame: PreviewFrame | null;
  watchContext: WatchContextState | null;
  resolveImageUrl?: (uri: string | undefined | null) => string;
  onClearWatchContext: () => void;
  onSelectContextFilter: (filterId: string) => void;
  onTogglePreview: (enabled: boolean) => void;
  onSendKey: (key: NavigationKey) => void;
  onSendTouchDelta: (frame: TouchDeltaFrame) => void;
  onSendVolume: (opts: { delta?: number; muted?: boolean }) => void;
  onTogglePlayPause?: () => void;
  onPlayChannel?: (channelId: string) => void;
  onQuickSwitchApp?: (appId: 'sweettv' | 'youtube' | 'home') => void;
  onSendText?: (text: string, submit?: boolean) => void;
}

const HOLD_THRESHOLD_MS = 450;
const TAP_MOVE_SLOP_PX = 8;

export const RemoteTab: React.FC<RemoteTabProps> = ({
  locale,
  player,
  channels = [],
  favourites = [],
  previewEnabled,
  previewFrame,
  watchContext,
  resolveImageUrl,
  onClearWatchContext,
  onSelectContextFilter,
  onTogglePreview,
  onSendKey,
  onSendTouchDelta,
  onSendVolume,
  onTogglePlayPause,
  onPlayChannel,
  onQuickSwitchApp,
  onSendText,
}) => {
  const [padMode, setPadMode] = useState<'dpad' | 'touchpad'>('dpad');
  const [sensitivity, setSensitivity] = useState<number>(1.2);
  const [previewSrc, setPreviewSrc] = useState<string | null>(null);
  const [textInput, setTextInput] = useState<string>('');

  // Touchpad tracking refs
  const activeTouchesRef = useRef<Map<number, { x: number; y: number }>>(new Map());
  const gestureRef = useRef<{
    pointerId: number;
    startX: number;
    startY: number;
    lastX: number;
    lastY: number;
    startTime: number;
    lastTime: number;
    moved: boolean;
    holdFired: boolean;
    vx: number;
    vy: number;
    holdTimer: ReturnType<typeof setTimeout> | null;
  } | null>(null);
  const inertiaRafRef = useRef<number | null>(null);
  const prevPreviewUrlRef = useRef<{ url: string; revoke: boolean } | null>(null);

  // Update JPEG preview object URL cleanly
  useEffect(() => {
    if (!previewEnabled || !previewFrame) {
      if (prevPreviewUrlRef.current?.revoke) {
        URL.revokeObjectURL(prevPreviewUrlRef.current.url);
      }
      prevPreviewUrlRef.current = null;
      setPreviewSrc(null);
      return;
    }

    const next = jpegBytesToUrl(previewFrame.jpeg);
    if (prevPreviewUrlRef.current?.revoke) {
      URL.revokeObjectURL(prevPreviewUrlRef.current.url);
    }
    prevPreviewUrlRef.current = next;
    setPreviewSrc(next.url);
  }, [previewEnabled, previewFrame]);

  useEffect(
    () => () => {
      if (prevPreviewUrlRef.current?.revoke) {
        URL.revokeObjectURL(prevPreviewUrlRef.current.url);
      }
      if (inertiaRafRef.current !== null && typeof cancelAnimationFrame === 'function') {
        cancelAnimationFrame(inertiaRafRef.current);
      }
    },
    []
  );

  const stopInertia = () => {
    if (inertiaRafRef.current !== null && typeof cancelAnimationFrame === 'function') {
      cancelAnimationFrame(inertiaRafRef.current);
      inertiaRafRef.current = null;
    }
  };

  const clearHoldTimer = () => {
    if (gestureRef.current?.holdTimer) {
      clearTimeout(gestureRef.current.holdTimer);
      gestureRef.current.holdTimer = null;
    }
  };

  const clampI16 = (v: number): number =>
    Math.max(-32768, Math.min(32767, Math.round(v)));

  const startInertia = (vxInit: number, vyInit: number) => {
    stopInertia();
    if (typeof requestAnimationFrame !== 'function') return;
    let vx = vxInit;
    let vy = vyInit;

    const step = () => {
      vx *= 0.84;
      vy *= 0.84;
      const dx = clampI16(vx * 16);
      const dy = clampI16(vy * 16);
      if (Math.abs(dx) < 1 && Math.abs(dy) < 1) {
        onSendTouchDelta({
          tap: false,
          phaseEnd: true,
          rightClick: false,
          scroll: false,
          dx: 0,
          dy: 0,
        });
        inertiaRafRef.current = null;
        return;
      }
      onSendTouchDelta({
        tap: false,
        phaseEnd: false,
        rightClick: false,
        scroll: false,
        dx,
        dy,
      });
      inertiaRafRef.current = requestAnimationFrame(step);
    };

    if (Math.hypot(vx, vy) > 0.25) {
      inertiaRafRef.current = requestAnimationFrame(step);
    }
  };

  const handleTouchPointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    stopInertia();
    activeTouchesRef.current.set(e.pointerId, { x: e.clientX, y: e.clientY });
    try {
      e.currentTarget.setPointerCapture(e.pointerId);
    } catch {
      // jsdom does not implement setPointerCapture
    }

    if (activeTouchesRef.current.size > 1) {
      clearHoldTimer();
      return;
    }

    const now = Date.now();
    const holdTimer = setTimeout(() => {
      if (gestureRef.current && !gestureRef.current.moved) {
        gestureRef.current.holdFired = true;
        onSendTouchDelta({
          tap: false,
          phaseEnd: true,
          rightClick: true,
          scroll: false,
          dx: 0,
          dy: 0,
        });
      }
    }, HOLD_THRESHOLD_MS);

    gestureRef.current = {
      pointerId: e.pointerId,
      startX: e.clientX,
      startY: e.clientY,
      lastX: e.clientX,
      lastY: e.clientY,
      startTime: now,
      lastTime: now,
      moved: false,
      holdFired: false,
      vx: 0,
      vy: 0,
      holdTimer,
    };
  };

  const handleTouchPointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    const prevTouch = activeTouchesRef.current.get(e.pointerId);
    if (!prevTouch) return;
    const rawDx = e.clientX - prevTouch.x;
    const rawDy = e.clientY - prevTouch.y;
    activeTouchesRef.current.set(e.pointerId, { x: e.clientX, y: e.clientY });

    const isTwoFingerScroll = activeTouchesRef.current.size >= 2;
    const scaledDx = clampI16(rawDx * sensitivity);
    const scaledDy = clampI16(rawDy * sensitivity);

    if (isTwoFingerScroll) {
      clearHoldTimer();
      if (scaledDx !== 0 || scaledDy !== 0) {
        onSendTouchDelta({
          tap: false,
          phaseEnd: false,
          rightClick: false,
          scroll: true,
          dx: scaledDx,
          dy: scaledDy,
        });
      }
      return;
    }

    const g = gestureRef.current;
    if (!g || g.pointerId !== e.pointerId) return;

    if (
      !g.moved &&
      Math.hypot(e.clientX - g.startX, e.clientY - g.startY) > TAP_MOVE_SLOP_PX
    ) {
      g.moved = true;
      clearHoldTimer();
    }

    if (g.moved && (scaledDx !== 0 || scaledDy !== 0)) {
      const now = Date.now();
      const dt = Math.max(1, now - g.lastTime);
      g.vx = (rawDx * sensitivity) / dt;
      g.vy = (rawDy * sensitivity) / dt;
      g.lastTime = now;
      g.lastX = e.clientX;
      g.lastY = e.clientY;
      onSendTouchDelta({
        tap: false,
        phaseEnd: false,
        rightClick: false,
        scroll: false,
        dx: scaledDx,
        dy: scaledDy,
      });
    }
  };

  const handleTouchPointerUp = (e: React.PointerEvent<HTMLDivElement>) => {
    const hadMultiTouch = activeTouchesRef.current.size >= 2;
    activeTouchesRef.current.delete(e.pointerId);

    const g = gestureRef.current;
    if (!g || g.pointerId !== e.pointerId) {
      if (hadMultiTouch) {
        onSendTouchDelta({
          tap: false,
          phaseEnd: true,
          rightClick: false,
          scroll: true,
          dx: 0,
          dy: 0,
        });
      }
      return;
    }

    clearHoldTimer();

    if (hadMultiTouch) {
      onSendTouchDelta({
        tap: false,
        phaseEnd: true,
        rightClick: false,
        scroll: true,
        dx: 0,
        dy: 0,
      });
      gestureRef.current = null;
      return;
    }

    if (!g.moved && !g.holdFired) {
      onSendTouchDelta({
        tap: true,
        phaseEnd: true,
        rightClick: false,
        scroll: false,
        dx: 0,
        dy: 0,
      });
    } else if (g.moved) {
      onSendTouchDelta({
        tap: false,
        phaseEnd: true,
        rightClick: false,
        scroll: false,
        dx: 0,
        dy: 0,
      });
      startInertia(g.vx, g.vy);
    }
    gestureRef.current = null;
  };

  const handlePreviewTap = (e: React.MouseEvent<HTMLDivElement>) => {
    const rect = e.currentTarget.getBoundingClientRect();
    const dx = rect.width > 0 ? clampI16((e.clientX - rect.left - rect.width / 2) * 0.5) : 0;
    const dy = rect.height > 0 ? clampI16((e.clientY - rect.top - rect.height / 2) * 0.5) : 0;
    onSendTouchDelta({
      tap: true,
      phaseEnd: true,
      rightClick: false,
      scroll: false,
      dx,
      dy,
    });
  };

  const muted = Boolean(player.muted);
  const isIdle = player.mode === 'idle';
  const resolveImg = (uri: string | undefined | null): string => {
    if (isFallbackArtUri(uri)) return getVectorFallbackArtUri('live-tv', 48);
    const resolved = resolveImageUrl ? resolveImageUrl(uri) : resolvePhoneImageUrl(uri);
    return resolved || getVectorFallbackArtUri('live-tv', 48);
  };

  const quickChannels = useMemo(() => {
    if (channels.length === 0) return [];
    const favSet = new Set(favourites);
    const prioritized = [
      ...channels.filter((ch) => favSet.has(`ch:${ch.id}`) || ch.favourite),
      ...channels.filter((ch) => !favSet.has(`ch:${ch.id}`) && !ch.favourite),
    ];
    return prioritized.slice(0, 4);
  }, [channels, favourites]);

  return (
    <div className="pr-tab-page pr-remote-page" data-testid="remote-tab">
      {/* Compact 2-Row Channel & App Quick Bar */}
      {(quickChannels.length > 0 || onQuickSwitchApp) && (
        <section className="pr-quick-bar" data-testid="remote-quick-bar">
          <div className="pr-quick-bar__row pr-quick-bar__row--apps" data-testid="remote-quick-apps">
            <button
              type="button"
              className={`pr-quick-pill ${player.sourceApp === 'sweettv' ? 'pr-quick-pill--active' : ''}`}
              data-testid="remote-quick-sweettv"
              onClick={() => onQuickSwitchApp?.('sweettv')}
            >
              <BrandMarkSvg name="live-tv" size={14} />
              <span>{t(locale, 'sweettv.title')}</span>
            </button>
            <button
              type="button"
              className={`pr-quick-pill ${player.sourceApp === 'youtube' ? 'pr-quick-pill--active' : ''}`}
              data-testid="remote-quick-youtube"
              onClick={() => onQuickSwitchApp?.('youtube')}
            >
              <BrandMarkSvg name="video-stream" size={14} />
              <span>{t(locale, 'youtube.title')}</span>
            </button>
            <button
              type="button"
              className="pr-quick-pill"
              data-testid="remote-quick-home"
              onClick={() => {
                onClearWatchContext();
                onQuickSwitchApp?.('home');
              }}
            >
              <SvgIcon name="home" size={14} />
              <span>{t(locale, 'remote.keyHome')}</span>
            </button>
          </div>
          {quickChannels.length > 0 && (
            <div className="pr-quick-bar__row pr-quick-bar__row--channels" data-testid="remote-quick-channels">
              {quickChannels.map((ch) => {
                const isActive = player.channelId === ch.id && player.mode !== 'idle';
                return (
                  <button
                    key={ch.id}
                    type="button"
                    data-testid={`remote-quick-ch-${ch.id}`}
                    className={`pr-quick-ch ${isActive ? 'pr-quick-ch--active' : ''}`}
                    onClick={() => onPlayChannel?.(ch.id)}
                  >
                    <img
                      className="pr-quick-ch__logo"
                      src={resolveImg(ch.logoUri)}
                      alt={ch.title}
                      onError={(e) => {
                        if (e.currentTarget.dataset.fallbackApplied === '1') return;
                        e.currentTarget.dataset.fallbackApplied = '1';
                        e.currentTarget.src = getVectorFallbackArtUri('live-tv', 48);
                      }}
                    />
                    <span className="pr-quick-ch__title">{ch.title}</span>
                  </button>
                );
              })}
            </div>
          )}
        </section>
      )}

      {/* Contextual Touch Bar (omits duplicate search button; clears on Home) */}
      {watchContext && (
        <div className="pr-touchbar" data-testid="contextual-touchbar">
          <div className="pr-touchbar__head">
            <span className="pr-touchbar__section" data-testid="touchbar-section-label">
              {watchContext.source === 'sweettv'
                ? t(locale, 'sweettv.title')
                : t(locale, 'youtube.title')}{' '}
              · {getLocalizedSectionLabel(locale, watchContext.source, watchContext.section)}
            </span>
            <button
              type="button"
              className="pr-touchbar__icon-btn"
              aria-label={t(locale, 'common.menu')}
              onClick={() => onSendKey('MENU')}
            >
              <SvgIcon name="menu" size={16} />
            </button>
          </div>
          <div className="pr-touchbar__chips pr-touchbar__chips--grid" data-testid="touchbar-chips-grid">
            {(watchContext.source === 'sweettv' && watchContext.section === 'channels'
              ? getLocalizedChannelTabs(locale)
              : watchContext.chips
            )
              .slice(0, 6)
              .map((chip) => (
                <button
                  key={chip.id}
                  type="button"
                  className={`pr-touchbar__chip ${
                    watchContext.filter === chip.id ? 'pr-touchbar__chip--active' : ''
                  }`}
                  onClick={() => onSelectContextFilter(chip.id)}
                >
                  {chip.label}
                </button>
              ))}
          </div>
        </div>
      )}

      {/* Corner Mode Switchers */}
      <div className="pr-remote-corners">
        <button
          type="button"
          data-testid="toggle-preview-btn"
          className={`pr-corner-pill ${previewEnabled ? 'pr-corner-pill--active' : ''}`}
          onClick={() => onTogglePreview(!previewEnabled)}
        >
          <SvgIcon name="tv" size={15} />
          <span>{t(locale, 'remote.preview')}</span>
        </button>

        <div className="pr-corner-seg">
          <button
            type="button"
            data-testid="mode-dpad-btn"
            className={`pr-corner-seg__btn ${padMode === 'dpad' ? 'pr-corner-seg__btn--active' : ''}`}
            onClick={() => setPadMode('dpad')}
          >
            {t(locale, 'remote.modeDpad')}
          </button>
          <button
            type="button"
            data-testid="mode-touchpad-btn"
            className={`pr-corner-seg__btn ${padMode === 'touchpad' ? 'pr-corner-seg__btn--active' : ''}`}
            onClick={() => setPadMode('touchpad')}
          >
            {t(locale, 'remote.modeTouchpad')}
          </button>
        </div>
      </div>

      {/* Live UI Preview Drawer (0x02) */}
      {previewEnabled && (
        <div
          className="pr-preview-drawer"
          data-testid="preview-drawer"
          onClick={handlePreviewTap}
        >
          {previewSrc ? (
            <img
              className="pr-preview-drawer__img"
              src={previewSrc}
              alt={t(locale, 'remote.preview')}
            />
          ) : (
            <div className="pr-preview-drawer__wait">{t(locale, 'common.loading')}</div>
          )}

          {previewFrame?.drmMasked && (
            <div
              className="pr-drm-shield"
              data-testid="drm-shield-overlay"
            >
              <span className="pr-drm-shield__badge">
                <SvgIcon name="info" size={15} />
                <span>{t(locale, 'remote.drmShield')}</span>
              </span>
            </div>
          )}
        </div>
      )}

      {/* Central Stage: Circular SVG D-Pad or 0x01 Touchpad */}
      <div className="pr-remote-stage">
        {padMode === 'dpad' ? (
          <div className="pr-dpad" data-testid="svg-dpad">
            <svg viewBox="0 0 240 240" className="pr-dpad__svg" aria-hidden="true">
              <circle
                cx="120"
                cy="120"
                r="114"
                fill={CSS_COLORS.surface}
              />
              <circle
                cx="120"
                cy="120"
                r="82"
                fill="none"
                stroke={CSS_COLORS.surfaceHover}
                strokeWidth="1.5"
                opacity="0.7"
              />
              <circle
                cx="120"
                cy="120"
                r="46"
                fill={CSS_COLORS.surfaceHover}
                stroke={CSS_COLORS.accentIce}
                strokeWidth="1.5"
                strokeOpacity="0.55"
              />
            </svg>
            <button
              type="button"
              className="pr-dpad__btn pr-dpad__btn--up"
              data-testid="dpad-up"
              aria-label="UP"
              onClick={() => onSendKey('UP')}
            >
              <SvgIcon name="chevron-up" size={22} />
            </button>
            <button
              type="button"
              className="pr-dpad__btn pr-dpad__btn--down"
              data-testid="dpad-down"
              aria-label="DOWN"
              onClick={() => onSendKey('DOWN')}
            >
              <SvgIcon name="chevron-down" size={22} />
            </button>
            <button
              type="button"
              className="pr-dpad__btn pr-dpad__btn--left"
              data-testid="dpad-left"
              aria-label="LEFT"
              onClick={() => onSendKey('LEFT')}
            >
              <SvgIcon name="chevron-left" size={22} />
            </button>
            <button
              type="button"
              className="pr-dpad__btn pr-dpad__btn--right"
              data-testid="dpad-right"
              aria-label="RIGHT"
              onClick={() => onSendKey('RIGHT')}
            >
              <SvgIcon name="chevron-right" size={22} />
            </button>
            <button
              type="button"
              className="pr-dpad__ok"
              data-testid="dpad-ok"
              onClick={() => onSendKey('OK')}
            >
              {t(locale, 'common.ok')}
            </button>
          </div>
        ) : (
          <div className="pr-touchpad-wrap">
            <div
              className="pr-touchpad"
              data-testid="touchpad-surface"
              onPointerDown={handleTouchPointerDown}
              onPointerMove={handleTouchPointerMove}
              onPointerUp={handleTouchPointerUp}
              onPointerCancel={handleTouchPointerUp}
              onWheel={(e) => {
                onSendTouchDelta({
                  tap: false,
                  phaseEnd: true,
                  rightClick: false,
                  scroll: true,
                  dx: clampI16(e.deltaX),
                  dy: clampI16(e.deltaY),
                });
              }}
            >
              <div className="pr-touchpad__hint">{t(locale, 'remote.touchpadHint')}</div>
            </div>
            <label className="pr-sensitivity-row">
              <span>{t(locale, 'remote.sensitivity')}</span>
              <input
                type="range"
                min={0.5}
                max={2.5}
                step={0.1}
                value={sensitivity}
                data-testid="touchpad-sensitivity"
                onChange={(e) => setSensitivity(Number(e.target.value))}
              />
              <span>{sensitivity.toFixed(1)}×</span>
            </label>
          </div>
        )}
      </div>

      {/* Keyboard / Text Input Bar (SEND_TEXT) */}
      <form
        className="pr-search-wrap pr-remote-text-form"
        data-testid="remote-text-form"
        onSubmit={(e) => {
          e.preventDefault();
          if (textInput.length > 0) {
            onSendText?.(textInput, true);
          }
        }}
      >
        <div className="pr-search-field">
          <SvgIcon name="keyboard" size={15} className="pr-search-field__icon" />
          <input
            type="text"
            className="pr-input pr-input--with-icon"
            data-testid="remote-text-input"
            maxLength={160}
            value={textInput}
            onChange={(e) => {
              const next = e.target.value;
              setTextInput(next);
              onSendText?.(next, false);
            }}
            placeholder={t(locale, 'remote.keyKeyboard')}
            aria-label={t(locale, 'remote.keyKeyboard')}
          />
        </div>
        <button
          type="submit"
          className="pr-mini-btn pr-mini-btn--accent"
          data-testid="remote-text-submit"
          aria-label={t(locale, 'common.ok')}
        >
          <SvgIcon name="chevron-right" size={18} />
        </button>
      </form>

      {/* Fixed Bottom Key Rows (4-col without duplicate Search; never shift when switching modes) */}
      <div className="pr-remote-keys" data-testid="remote-quick-keys">
        <button
          type="button"
          className="pr-key-btn pr-key-btn--stacked"
          data-testid="remote-key-back"
          onClick={() => onSendKey('BACK')}
        >
          <span className="pr-key-btn__icon" aria-hidden="true">
            <SvgIcon name="back" size={17} />
          </span>
          <span className="pr-key-btn__label">{t(locale, 'remote.keyBack')}</span>
        </button>
        <button
          type="button"
          className="pr-key-btn pr-key-btn--stacked"
          data-testid="remote-key-home"
          onClick={() => {
            onClearWatchContext();
            onSendKey('HOME');
          }}
        >
          <span className="pr-key-btn__icon" aria-hidden="true">
            <SvgIcon name="home" size={17} />
          </span>
          <span className="pr-key-btn__label">{t(locale, 'remote.keyHome')}</span>
        </button>
        <button
          type="button"
          className="pr-key-btn pr-key-btn--stacked"
          data-testid="remote-key-menu"
          onClick={() => onSendKey('MENU')}
        >
          <span className="pr-key-btn__icon" aria-hidden="true">
            <SvgIcon name="menu" size={17} />
          </span>
          <span className="pr-key-btn__label">{t(locale, 'remote.keyMenu')}</span>
        </button>
        <button
          type="button"
          className="pr-key-btn pr-key-btn--stacked"
          data-testid="remote-key-info"
          onClick={() => onSendKey('INFO')}
        >
          <span className="pr-key-btn__icon" aria-hidden="true">
            <SvgIcon name="info" size={17} />
          </span>
          <span className="pr-key-btn__label">{t(locale, 'common.info')}</span>
        </button>
      </div>

      {/* Tactile Play/Pause & Volume Row */}
      <div className="pr-remote-vol" data-testid="remote-media-controls">
        <button
          type="button"
          className={`pr-key-btn ${!isIdle && !player.paused ? 'pr-key-btn--active' : ''}`}
          data-testid="remote-play-pause"
          disabled={isIdle}
          aria-label={player.paused || isIdle ? t(locale, 'player.play') : t(locale, 'player.pause')}
          onClick={() => onTogglePlayPause?.()}
        >
          <SvgIcon name={player.paused || isIdle ? 'play' : 'pause'} size={18} />
        </button>
        <button
          type="button"
          className="pr-key-btn"
          data-testid="remote-vol-down"
          aria-label={`${t(locale, 'player.volume')} -`}
          onClick={() => onSendVolume({ delta: -10 })}
        >
          <SvgIcon name="volume-down" size={17} />
          <span>-</span>
        </button>
        <button
          type="button"
          className={`pr-key-btn ${muted ? 'pr-key-btn--active' : ''}`}
          data-testid="remote-vol-mute"
          aria-label={muted ? t(locale, 'player.unmute') : t(locale, 'player.mute')}
          onClick={() => onSendVolume({ muted: !muted })}
        >
          <SvgIcon name="mute" size={17} />
        </button>
        <button
          type="button"
          className="pr-key-btn"
          data-testid="remote-vol-up"
          aria-label={`${t(locale, 'player.volume')} +`}
          onClick={() => onSendVolume({ delta: 10 })}
        >
          <SvgIcon name="volume-up" size={17} />
          <span>+</span>
        </button>
      </div>
    </div>
  );
};
