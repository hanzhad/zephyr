import type { ReactElement } from 'react';
import { formatClockTime, formatDurationMs, t } from '@tvos/protocol';
import {
  AMBIENT_BOTTOM_SCRIM_URI,
  AMBIENT_TOP_SCRIM_URI,
  Box,
  COLORS,
  GlassButton,
  ImageBox,
  SAFE_CONTENT_WIDTH,
  SAFE_MARGIN_H,
  SAFE_MARGIN_V,
  SPACING,
  Stack,
  StatusPill,
  TV_HEIGHT,
  TV_WIDTH,
  Text,
  TimelineScrubber,
  type IconName,
  type ThemeMode,
} from '@tvos/ui-kit';
import type { TvShellStore } from '../hooks/useTvShellStore.js';

export interface PlayerOsdProps {
  store: TvShellStore;
  theme?: ThemeMode;
}

export function PlayerOsd({ store, theme = 'light' }: PlayerOsdProps): ReactElement {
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

  const minMs = isVod ? 0 : snap.window.minSeekMs;
  const maxMs = isVod
    ? Math.max(1, snap.window.maxSeekMs)
    : Math.max(minMs + 1, resolved.liveEdgeMs);
  const spanMs = Math.max(1, maxMs - minMs);
  const knobFrac = Math.max(0, Math.min(1, (resolved.positionMs - minMs) / spanMs));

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
          .map((p, idx) => ({
            id: `${p.id}-${idx}`,
            position: (p.startMs - minMs) / spanMs,
          }))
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
    <Box
      width={TV_WIDTH}
      height={TV_HEIGHT}
      backgroundColor={COLORS.transparent}
      flexDirection="column"
      justifyContent="space-between"
    >
      {/* Top gradient scrim */}
      <Box position="absolute" top={0} left={0} width={TV_WIDTH} height={240}>
        <ImageBox
          src={AMBIENT_TOP_SCRIM_URI}
          width={TV_WIDTH}
          height={240}
          radius={0}
          resizeMode="cover"
          theme={theme}
        />
      </Box>

      {/* Bottom gradient scrim */}
      <Box position="absolute" bottom={0} left={0} width={TV_WIDTH} height={440}>
        <ImageBox
          src={AMBIENT_BOTTOM_SCRIM_URI}
          width={TV_WIDTH}
          height={440}
          radius={0}
          resizeMode="cover"
          theme={theme}
        />
      </Box>

      {/* Top OSD Bar */}
      <Box
        paddingHorizontal={SAFE_MARGIN_H}
        paddingVertical={SPACING.xl}
        flexDirection="row"
        justifyContent="space-between"
        alignItems="flex-start"
      >
        <Stack direction="column" gap={SPACING.xs} style={{ width: 1200 }}>
          <Stack direction="row" align="center" gap={SPACING.sm}>
            <StatusPill
              label={modeLabel}
              tone={resolved.effectiveMode === 'live' ? 'live' : 'accent'}
              showDot={resolved.effectiveMode === 'live'}
              theme={theme}
            />
            {activeChannel ? (
              <StatusPill
                label={`${activeChannel.number}. ${activeChannel.title}`}
                tone="neutral"
                theme={theme}
              />
            ) : null}
            {showAbr720 ? (
              <StatusPill
                label={t(locale, 'player.abr720Notice')}
                tone="warning"
                theme={theme}
              />
            ) : null}
          </Stack>

          <Text role="displayMd" tone="onPrimary" theme={theme} maxLines={1}>
            {resolved.currentProgram?.title ?? snap.title ?? ''}
          </Text>

          {nextProgLabel ? (
            <Text role="bodyMd" tone="inverse" theme={theme} maxLines={1}>
              {nextProgLabel}
            </Text>
          ) : null}
        </Stack>

        <Stack direction="column" align="flex-end" gap={SPACING.xs}>
          <StatusPill
            label={formatClockTime(store.clockNowMs)}
            mono
            theme={theme}
          />
          <StatusPill
            icon={snap.muted ? 'mute' : 'volumeUp'}
            label={`${snap.abrCap ?? '1080p'} · ${t(locale, 'player.volume')}: ${snap.volume ?? 65}%`}
            theme={theme}
          />
        </Stack>
      </Box>

      {/* Bottom Floating Frosted-Glass Control Deck */}
      <Box
        paddingHorizontal={SAFE_MARGIN_H}
        paddingVertical={SAFE_MARGIN_V}
        flexDirection="column"
        gap={SPACING.md}
      >
        <Stack direction="row" align="center" justify="space-between">
          <StatusPill label={leftTimeLabel} mono theme={theme} />
          <StatusPill label={centerTimeLabel} tone="accent" mono theme={theme} />
          <StatusPill label={rightTimeLabel} mono theme={theme} />
        </Stack>

        {/* Zone 1: Floating Frosted-Glass TimelineScrubber (owns sole Primary Play/Pause button) */}
        <TimelineScrubber
          progress={knobFrac}
          elapsedLabel={leftTimeLabel}
          durationLabel={rightTimeLabel}
          paused={snap.paused}
          playPauseFocused={
            !activeModalOpen &&
            focus.zone === 'player_transport' &&
            focus.index === 2
          }
          scrubberFocused={!activeModalOpen && focus.zone === 'player_scrubber'}
          isLive={resolved.effectiveMode === 'live'}
          liveLabel={t(locale, 'common.live')}
          ticks={epgTicks}
          width={SAFE_CONTENT_WIDTH}
          theme={theme}
        />

        {/* Zone 2: Transport Cluster (tonal/secondary so TimelineScrubber stays sole Primary CTA) */}
        <Stack direction="row" align="center" gap={SPACING.sm}>
          {transportButtons.map((btn, idx) => {
            const focused =
              !activeModalOpen &&
              focus.zone === 'player_transport' &&
              focus.index === idx;
            const isPlay = idx === 2;
            return (
              <GlassButton
                key={`${btn.label}-${idx}`}
                label={btn.label}
                icon={btn.icon}
                variant={isPlay ? 'tonal' : 'secondary'}
                height={40}
                focused={focused && !isPlay}
                theme={theme}
              />
            );
          })}
        </Stack>

        {/* Zone 3: Speed Pills + Info + Minimize + Guide */}
        <Stack direction="row" align="center" justify="space-between">
          <Stack direction="row" align="center" gap={SPACING.sm}>
            <StatusPill label={t(locale, 'player.speed')} theme={theme} />
            {speedButtons.map((btn, idx) => {
              const focused =
                !activeModalOpen &&
                focus.zone === 'player_speed' &&
                focus.index === idx;
              const isSelected = btn.val > 0 && resolved.effectiveSpeed === btn.val;
              return (
                <GlassButton
                  key={btn.label}
                  label={btn.label}
                  icon={btn.icon}
                  variant={isSelected ? 'tonal' : 'secondary'}
                  height={40}
                  focused={focused}
                  theme={theme}
                />
              );
            })}
          </Stack>

          {timeline.hasPendingTx ? (
            <StatusPill
              label={t(locale, 'common.loading')}
              tone="accent"
              theme={theme}
            />
          ) : null}
        </Stack>
      </Box>
    </Box>
  );
}
