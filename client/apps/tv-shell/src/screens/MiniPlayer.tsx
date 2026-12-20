import type { ReactElement } from 'react';
import { t } from '@tvos/protocol';
import {
  Box,
  COLORS,
  GlassButton,
  GlassCard,
  ImageBox,
  RADII,
  SAFE_MARGIN_H,
  SAFE_MARGIN_V,
  SPACING,
  Stack,
  StatusPill,
  Surface,
  Text,
} from '@tvos/ui-kit';
import type { TvShellStore } from '../hooks/useTvShellStore.js';

export interface MiniPlayerProps {
  store: TvShellStore;
}

export const MINI_PLAYER_WIDTH = 480;
export const MINI_PLAYER_HEIGHT = 270;

export function MiniPlayer({ store }: MiniPlayerProps): ReactElement | null {
  if (!store.miniPlayerActive) return null;

  const { locale, focus, timeline } = store;
  const snap = timeline.effectiveSnapshot;
  const resolved = timeline.resolved;
  const activeModalOpen = store.activeModal !== null;
  const zoneActive = !activeModalOpen && focus.zone === 'mini_player';

  const isLive = resolved.effectiveMode === 'live';
  const modeBadge = isLive
    ? t(locale, 'player.modeLive')
    : resolved.effectiveMode === 'archive'
      ? t(locale, 'player.modeArchive')
      : t(locale, 'player.modeVod');

  const clampedProgress = Math.max(0, Math.min(1, resolved.progressFraction));
  const fillPercent = `${Math.round(clampedProgress * 100)}%` as `${number}%`;

  return (
    <Box
      position="absolute"
      right={SAFE_MARGIN_H}
      bottom={SAFE_MARGIN_V}
      width={MINI_PLAYER_WIDTH}
      height={MINI_PLAYER_HEIGHT}
      borderRadius={RADII.xl}
      overflow="hidden"
    >
      {snap.posterUri ? (
        <Box
          position="absolute"
          top={0}
          left={0}
          width={MINI_PLAYER_WIDTH}
          height={MINI_PLAYER_HEIGHT}
          opacity={0.38}
        >
          <ImageBox
            src={snap.posterUri}
            width={MINI_PLAYER_WIDTH}
            height={MINI_PLAYER_HEIGHT}
            radius={RADII.xl}
            resizeMode="cover"
            theme="light"
          />
        </Box>
      ) : null}

      <GlassCard
        intensity="elevated"
        theme="light"
        radius={RADII.xl}
        padding={SPACING.md}
        style={{
          width: MINI_PLAYER_WIDTH,
          height: MINI_PLAYER_HEIGHT,
          justifyContent: 'space-between',
        }}
      >
        <Stack direction="row" align="center" justify="space-between" gap={SPACING.sm}>
          <StatusPill
            label={modeBadge}
            tone={isLive ? 'live' : 'accent'}
            showDot={isLive}
            theme="light"
          />
          <Text role="labelSm" tone="secondary" theme="light" maxLines={1}>
            {t(locale, 'player.miniPlayerExpand')}
          </Text>
        </Stack>

        <Stack direction="column" gap={SPACING.sm}>
          <Text role="titleMd" tone="primary" theme="light" maxLines={1}>
            {resolved.currentProgram?.title ?? snap.title ?? ''}
          </Text>

          <Stack direction="row" align="center" gap={SPACING.sm}>
            <GlassButton
              label={t(locale, 'common.open')}
              icon="play"
              variant="primary"
              height={40}
              focused={zoneActive && focus.index === 0}
              theme="light"
              style={{ flexGrow: 1 }}
            />
            <GlassButton
              label={t(locale, 'player.stop')}
              icon="close"
              variant="secondary"
              height={40}
              width={144}
              focused={zoneActive && focus.index === 1}
              theme="light"
            />
          </Stack>

          <Box
            width="100%"
            height={6}
            borderRadius={RADII.full}
            backgroundColor={COLORS.progressTrack}
            overflow="hidden"
          >
            <Surface
              level={isLive ? 'live' : 'primary'}
              theme="light"
              radius={RADII.full}
              style={{ width: fillPercent, height: '100%' }}
            />
          </Box>
        </Stack>
      </GlassCard>
    </Box>
  );
}
