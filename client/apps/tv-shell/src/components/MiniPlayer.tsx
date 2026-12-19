import type { ReactElement } from 'react';
import { Image, Text, View } from '@tvos/reconciler';
import { t } from '@tvos/protocol';
import { Button, ProgressBar } from '@tvos/ui-kit';
import type { TvShellStore } from '../hooks/useTvShellStore.js';
import {
  COLORS,
  RADII,
  SAFE_MARGIN_H,
  SAFE_MARGIN_V,
  TYPOGRAPHY,
} from '../theme.js';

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

  const modeBadge =
    resolved.effectiveMode === 'live'
      ? t(locale, 'player.modeLive')
      : resolved.effectiveMode === 'archive'
        ? t(locale, 'player.modeArchive')
        : t(locale, 'player.modeVod');

  return (
    <View
      style={{
        position: 'absolute',
        right: SAFE_MARGIN_H,
        bottom: SAFE_MARGIN_V,
        width: MINI_PLAYER_WIDTH,
        height: MINI_PLAYER_HEIGHT,
        borderRadius: RADII.xxl,
        backgroundColor: COLORS.surface,
        overflow: 'hidden',
        justifyContent: 'space-between',
      }}
    >
      {/* Background video-frame poster */}
      {snap.posterUri ? (
        <Image
          src={snap.posterUri}
          resizeMode="cover"
          style={{
            position: 'absolute',
            top: 0,
            left: 0,
            width: MINI_PLAYER_WIDTH,
            height: MINI_PLAYER_HEIGHT,
            opacity: 0.45,
          }}
        />
      ) : null}

      {/* Top badge row */}
      <View
        style={{
          paddingHorizontal: 18,
          paddingVertical: 14,
          flexDirection: 'row',
          justifyContent: 'space-between',
          alignItems: 'center',
        }}
      >
        <View
          style={{
            backgroundColor:
              resolved.effectiveMode === 'live'
                ? COLORS.accentSignal
                : COLORS.accentIce,
            borderRadius: RADII.xs,
            paddingHorizontal: 10,
            paddingVertical: 4,
          }}
        >
          <Text
            maxLines={1}
            style={{
              ...TYPOGRAPHY.meta,
              color:
                resolved.effectiveMode === 'live'
                  ? COLORS.white
                  : COLORS.textDark,
              fontWeight: 700,
            }}
          >
            {modeBadge}
          </Text>
        </View>
        <Text maxLines={1} style={{ ...TYPOGRAPHY.meta, color: COLORS.textPrimary }}>
          {t(locale, 'player.miniPlayerExpand')}
        </Text>
      </View>

      {/* Bottom info + Expand / Stop buttons + Progress */}
      <View style={{ backgroundColor: COLORS.overlay, padding: 14, gap: 10 }}>
        <Text maxLines={1} style={TYPOGRAPHY.cardTitle}>
          {resolved.currentProgram?.title ?? snap.title ?? ''}
        </Text>

        <View style={{ flexDirection: 'row', gap: 12 }}>
          <Button
            label={t(locale, 'common.open')}
            icon="play"
            variant="primary"
            accentColor={COLORS.accentIce}
            size="sm"
            focused={zoneActive && focus.index === 0}
            style={{ flexGrow: 1 }}
          />
          <Button
            label={t(locale, 'player.stop')}
            icon="close"
            variant="secondary"
            size="sm"
            focused={zoneActive && focus.index === 1}
            width={144}
          />
        </View>

        <ProgressBar
          width={MINI_PLAYER_WIDTH - 28}
          height={4}
          fraction={resolved.progressFraction}
          fillColor={
            resolved.effectiveMode === 'live'
              ? COLORS.accentSignal
              : COLORS.accentIce
          }
          minFillWidth={8}
        />
      </View>
    </View>
  );
}
