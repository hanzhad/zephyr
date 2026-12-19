import type { ReactElement } from 'react';
import { Image, Text, View } from '@tvos/reconciler';
import { formatClockTime, formatDurationMs, t } from '@tvos/protocol';
import {
  AMBIENT_BOTTOM_SCRIM_URI,
  AMBIENT_TOP_SCRIM_URI,
  Button,
  Icon,
  type IconName,
} from '@tvos/ui-kit';
import type { TvShellStore } from '../hooks/useTvShellStore.js';
import {
  COLORS,
  RADII,
  SAFE_CONTENT_WIDTH,
  SAFE_MARGIN_H,
  SAFE_MARGIN_V,
  TV_HEIGHT,
  TV_WIDTH,
  TYPOGRAPHY,
} from '../theme.js';
import { FocusFrame } from './FocusFrame.js';

export interface PlayerOsdProps {
  store: TvShellStore;
}

export function PlayerOsd({ store }: PlayerOsdProps): ReactElement {
  const { locale, focus, timeline, channels, allPrograms } = store;
  const snap = timeline.effectiveSnapshot;
  const resolved = timeline.resolved;
  const activeModalOpen = store.activeModal !== null;

  const isVod = resolved.effectiveMode === 'vod';
  const isLiveOrArchive =
    resolved.effectiveMode === 'live' || resolved.effectiveMode === 'archive';

  const activeChannel = snap.channelId
    ? channels.find((c) => c.id === snap.channelId)
    : undefined;

  const modeLabel =
    resolved.effectiveMode === 'live'
      ? t(locale, 'player.modeLive')
      : resolved.effectiveMode === 'archive'
        ? t(locale, 'player.modeArchive')
        : t(locale, 'player.modeVod');

  const lagLabel =
    isLiveOrArchive && resolved.lagFromLiveMs > 2000
      ? t(locale, 'player.behindLive', {
          lag: `-${formatDurationMs(resolved.lagFromLiveMs)}`,
        })
      : isLiveOrArchive
        ? t(locale, 'common.live')
        : '';

  const barWidth = SAFE_CONTENT_WIDTH;
  const minMs = isVod ? 0 : snap.window.minSeekMs;
  const maxMs = isVod
    ? Math.max(1, snap.window.maxSeekMs)
    : Math.max(minMs + 1, resolved.liveEdgeMs);
  const spanMs = Math.max(1, maxMs - minMs);
  const knobFrac = Math.max(0, Math.min(1, (resolved.positionMs - minMs) / spanMs));

  // Gold EPG boundary ticks within [minMs, maxMs]
  const epgTicks =
    isLiveOrArchive && snap.channelId
      ? allPrograms
          .filter(
            (p) =>
              p.channelId === snap.channelId &&
              p.startMs > minMs &&
              p.startMs < maxMs
          )
          .slice(-24)
          .map((p) => (p.startMs - minMs) / spanMs)
      : [];

  const leftTimeLabel = isVod
    ? formatDurationMs(resolved.positionMs)
    : formatClockTime(minMs);
  const centerTimeLabel = isVod
    ? `${formatDurationMs(resolved.positionMs)} / ${formatDurationMs(maxMs)}`
    : `${formatClockTime(resolved.positionMs)}${lagLabel ? ` · ${lagLabel}` : ''}`;
  const rightTimeLabel = isVod
    ? formatDurationMs(maxMs)
    : formatClockTime(resolved.liveEdgeMs);

  const nextProgLabel = resolved.nextProgram
    ? t(locale, 'player.nextAt', {
        time: formatClockTime(resolved.nextProgram.startMs),
        title: resolved.nextProgram.title,
      })
    : '';

  const transportButtons: ReadonlyArray<{ label: string; icon: IconName }> = [
    { label: t(locale, 'player.prev'), icon: 'chevronLeft' },
    {
      label: t(locale, isVod ? 'player.jumpMinus10' : 'player.jumpMinus15'),
      icon: 'rewind15',
    },
    {
      label: snap.paused ? t(locale, 'player.play') : t(locale, 'player.pause'),
      icon: snap.paused ? 'play' : 'pause',
    },
    {
      label: t(locale, isVod ? 'player.jumpPlus30' : 'player.jumpPlus1m'),
      icon: 'forward60',
    },
    { label: t(locale, 'player.next'), icon: 'chevronRight' },
    { label: t(locale, 'player.fromStart'), icon: 'replay' },
    ...(isLiveOrArchive
      ? [{ label: t(locale, 'player.toLive'), icon: 'tv' as IconName }]
      : []),
  ];

  const speedButtons: ReadonlyArray<{ label: string; val: number; icon?: IconName }> = [
    { label: '1x', val: 1 },
    { label: '1.25x', val: 1.25 },
    { label: '1.5x', val: 1.5 },
    { label: '2x', val: 2 },
    { label: t(locale, 'common.info'), val: 0, icon: 'info' },
    { label: t(locale, 'common.back'), val: -1, icon: 'back' },
    ...(isLiveOrArchive && activeChannel
      ? [{ label: t(locale, 'sweettv.guide'), val: -2, icon: 'guide' as IconName }]
      : []),
  ];

  const showAbr720 = resolved.effectiveSpeed > 1.25 || snap.abrCap === '720p';

  return (
    <View
      style={{
        width: TV_WIDTH,
        height: TV_HEIGHT,
        backgroundColor: COLORS.transparent,
        justifyContent: 'space-between',
      }}
    >
      {/* Top gradient scrim */}
      <Image
        src={AMBIENT_TOP_SCRIM_URI}
        resizeMode="cover"
        style={{
          position: 'absolute',
          top: 0,
          left: 0,
          width: TV_WIDTH,
          height: 240,
        }}
      />

      {/* Bottom gradient scrim */}
      <Image
        src={AMBIENT_BOTTOM_SCRIM_URI}
        resizeMode="cover"
        style={{
          position: 'absolute',
          bottom: 0,
          left: 0,
          width: TV_WIDTH,
          height: 440,
        }}
      />

      {/* Top OSD Bar */}
      <View
        style={{
          paddingHorizontal: SAFE_MARGIN_H,
          paddingVertical: 32,
          flexDirection: 'row',
          justifyContent: 'space-between',
          alignItems: 'flex-start',
        }}
      >
        <View style={{ gap: 6, width: 1200 }}>
          <View style={{ flexDirection: 'row', alignItems: 'center', gap: 14 }}>
            <View
              style={{
                backgroundColor:
                  resolved.effectiveMode === 'live'
                    ? COLORS.accentSignal
                    : resolved.effectiveMode === 'archive'
                      ? COLORS.accentIce
                      : COLORS.elevatedBright,
                borderRadius: RADII.xs,
                paddingHorizontal: 14,
                paddingVertical: 4,
              }}
            >
              <Text
                maxLines={1}
                style={{
                  ...TYPOGRAPHY.meta,
                  color:
                    resolved.effectiveMode === 'archive'
                      ? COLORS.textDark
                      : COLORS.white,
                  fontWeight: 700,
                }}
              >
                {modeLabel}
              </Text>
            </View>
            {activeChannel ? (
              <Text maxLines={1} style={{ ...TYPOGRAPHY.cardTitle, color: COLORS.accentIce }}>
                {activeChannel.number}. {activeChannel.title}
              </Text>
            ) : null}
            {showAbr720 ? (
              <View
                style={{
                  backgroundColor: COLORS.elevatedBright,
                  borderRadius: RADII.xs,
                  paddingHorizontal: 12,
                  paddingVertical: 4,
                }}
              >
                <Text maxLines={1} style={{ ...TYPOGRAPHY.meta, color: COLORS.gold }}>
                  {t(locale, 'player.abr720Notice')}
                </Text>
              </View>
            ) : null}
          </View>
          <Text maxLines={1} style={TYPOGRAPHY.heroTitle}>
            {resolved.currentProgram?.title ?? snap.title ?? ''}
          </Text>
          {nextProgLabel ? (
            <Text maxLines={1} style={TYPOGRAPHY.meta}>
              {nextProgLabel}
            </Text>
          ) : null}
        </View>

        <View style={{ alignItems: 'flex-end', gap: 6 }}>
          <Text maxLines={1} style={TYPOGRAPHY.sectionTitle}>
            {formatClockTime(store.clockNowMs)}
          </Text>
          <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8 }}>
            <Icon
              name={snap.muted ? 'mute' : 'volumeUp'}
              size={20}
              color={COLORS.textMuted}
            />
            <Text maxLines={1} style={TYPOGRAPHY.meta}>
              {snap.abrCap ?? '1080p'} · {t(locale, 'player.volume')}: {snap.volume ?? 65}%
            </Text>
          </View>
        </View>
      </View>

      {/* Bottom Control Scrim */}
      <View
        style={{
          paddingHorizontal: SAFE_MARGIN_H,
          paddingVertical: SAFE_MARGIN_V - 12,
          gap: 18,
        }}
      >
        {/* Time Row */}
        <View
          style={{
            flexDirection: 'row',
            justifyContent: 'space-between',
            alignItems: 'center',
          }}
        >
          <Text maxLines={1} style={TYPOGRAPHY.meta}>
            {leftTimeLabel}
          </Text>
          <Text maxLines={1} style={{ ...TYPOGRAPHY.cardTitle, color: COLORS.textPrimary }}>
            {centerTimeLabel}
          </Text>
          <Text maxLines={1} style={TYPOGRAPHY.meta}>
            {rightTimeLabel}
          </Text>
        </View>

        {/* Zone 1: Scrub Bar with Gold EPG Ticks */}
        <FocusFrame
          focused={!activeModalOpen && focus.zone === 'player_scrubber'}
          borderRadius={RADII.md}
        >
          <View
            style={{
              width: barWidth - 8,
              height: 28,
              backgroundColor: COLORS.surface,
              borderRadius: RADII.md,
              justifyContent: 'center',
              overflow: 'hidden',
            }}
          >
            {/* Filled track */}
            <View
              style={{
                position: 'absolute',
                left: 0,
                top: 8,
                height: 12,
                width: Math.max(12, Math.round((barWidth - 8) * knobFrac)),
                backgroundColor:
                  resolved.effectiveMode === 'live'
                    ? COLORS.accentSignal
                    : COLORS.accentIce,
                borderRadius: 6,
              }}
            />
            {/* Gold EPG boundary ticks */}
            {epgTicks.map((frac, i) => (
              <View
                key={i}
                style={{
                  position: 'absolute',
                  left: Math.round((barWidth - 12) * frac),
                  top: 3,
                  width: 3,
                  height: 22,
                  backgroundColor: COLORS.gold,
                }}
              />
            ))}
            {/* Thumb knob */}
            <View
              style={{
                position: 'absolute',
                left: Math.max(0, Math.round((barWidth - 28) * knobFrac)),
                top: 2,
                width: 24,
                height: 24,
                borderRadius: 12,
                backgroundColor: COLORS.white,
              }}
            />
          </View>
        </FocusFrame>

        {/* Zone 2: Transport Cluster */}
        <View style={{ flexDirection: 'row', gap: 14, alignItems: 'center' }}>
          {transportButtons.map((btn, idx) => {
            const focused =
              !activeModalOpen &&
              focus.zone === 'player_transport' &&
              focus.index === idx;
            const isPlay = idx === 2;
            return (
              <Button
                key={idx}
                label={btn.label}
                icon={btn.icon}
                variant={isPlay ? 'primary' : 'secondary'}
                accentColor={COLORS.white}
                size="lg"
                focused={focused}
              />
            );
          })}
        </View>

        {/* Zone 3: Speed Pills + Info + Minimize + Guide */}
        <View
          style={{
            flexDirection: 'row',
            justifyContent: 'space-between',
            alignItems: 'center',
          }}
        >
          <View style={{ flexDirection: 'row', gap: 12, alignItems: 'center' }}>
            <Text maxLines={1} style={TYPOGRAPHY.meta}>
              {t(locale, 'player.speed')}:
            </Text>
            {speedButtons.map((btn, idx) => {
              const focused =
                !activeModalOpen &&
                focus.zone === 'player_speed' &&
                focus.index === idx;
              const isSelected = btn.val > 0 && resolved.effectiveSpeed === btn.val;
              return (
                <Button
                  key={btn.label}
                  label={btn.label}
                  icon={btn.icon}
                  variant={isSelected ? 'primary' : 'secondary'}
                  accentColor={COLORS.accentIce}
                  size="sm"
                  focused={focused}
                />
              );
            })}
          </View>

          {timeline.hasPendingTx ? (
            <Text maxLines={1} style={{ ...TYPOGRAPHY.meta, color: COLORS.accentIce }}>
              {t(locale, 'common.loading')}
            </Text>
          ) : null}
        </View>
      </View>
    </View>
  );
}
