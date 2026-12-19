import type { ReactElement } from 'react';
import { Image, Text, View } from '@tvos/reconciler';
import { formatClockTime, t } from '@tvos/protocol';
import {
  AMBIENT_BOTTOM_SCRIM_URI,
  AMBIENT_TOP_SCRIM_URI,
  AppTile,
  BrandMark,
  FocusFrame,
  Icon,
  QrCode,
  type BrandMarkName,
} from '@tvos/ui-kit';
import {
  COLORS,
  RADII,
  SAFE_MARGIN_H,
  SAFE_MARGIN_V,
  TV_HEIGHT,
  TV_WIDTH,
  TYPOGRAPHY,
} from '@tvos/ui-kit/tokens';
import { HOME_APP_ITEMS } from '../focus-engine.js';
import type { TvShellStore } from '../hooks/useTvShellStore.js';
import { getLocalizedSectionLabel } from '../utils/channels.js';

export interface HomeScreenProps {
  store: TvShellStore;
}

/**
 * Rich 1920x1080 atmospheric alpine twilight backdrop (CJ-1) rendered as a deterministic
 * SVG data URI so HomeScreen always displays a living ambient wallpaper — never a flat #111 void.
 */
const AMBIENT_WALLPAPER_SVG = [
  '<svg xmlns="http://www.w3.org/2000/svg" width="1920" height="1080" viewBox="0 0 1920 1080" preserveAspectRatio="xMidYMid slice">',
  '<defs>',
  '<linearGradient id="sky" x1="0%" y1="0%" x2="100%" y2="100%">',
  '<stop offset="0%" stop-color="#0C1729"/>',
  '<stop offset="38%" stop-color="#172A45"/>',
  '<stop offset="72%" stop-color="#27364F"/>',
  '<stop offset="100%" stop-color="#1B1F30"/>',
  '</linearGradient>',
  '<radialGradient id="glow1" cx="72%" cy="32%" r="48%">',
  '<stop offset="0%" stop-color="#5B8FD9" stop-opacity="0.48"/>',
  '<stop offset="52%" stop-color="#2B5288" stop-opacity="0.22"/>',
  '<stop offset="100%" stop-color="#0B0D11" stop-opacity="0"/>',
  '</radialGradient>',
  '<radialGradient id="glow2" cx="28%" cy="54%" r="44%">',
  '<stop offset="0%" stop-color="#D98B5F" stop-opacity="0.34"/>',
  '<stop offset="55%" stop-color="#7A4856" stop-opacity="0.16"/>',
  '<stop offset="100%" stop-color="#0B0D11" stop-opacity="0"/>',
  '</radialGradient>',
  '<linearGradient id="ridgeFar" x1="0%" y1="0%" x2="0%" y2="100%">',
  '<stop offset="0%" stop-color="#283B57" stop-opacity="0.88"/>',
  '<stop offset="100%" stop-color="#111722" stop-opacity="0.96"/>',
  '</linearGradient>',
  '<linearGradient id="ridgeMid" x1="0%" y1="0%" x2="0%" y2="100%">',
  '<stop offset="0%" stop-color="#1B283C" stop-opacity="0.94"/>',
  '<stop offset="100%" stop-color="#0D1119" stop-opacity="0.98"/>',
  '</linearGradient>',
  '<linearGradient id="ridgeNear" x1="0%" y1="0%" x2="0%" y2="100%">',
  '<stop offset="0%" stop-color="#121925" stop-opacity="0.98"/>',
  '<stop offset="100%" stop-color="#0B0D11" stop-opacity="1"/>',
  '</linearGradient>',
  '</defs>',
  '<rect width="1920" height="1080" fill="url(#sky)"/>',
  '<rect width="1920" height="1080" fill="url(#glow1)"/>',
  '<rect width="1920" height="1080" fill="url(#glow2)"/>',
  '<path d="M0 640 C 260 540, 480 560, 740 490 C 980 425, 1210 470, 1460 400 C 1660 345, 1810 385, 1920 360 L 1920 1080 L 0 1080 Z" fill="url(#ridgeFar)"/>',
  '<path d="M0 720 C 310 640, 560 695, 860 615 C 1150 538, 1390 610, 1680 540 C 1790 515, 1865 530, 1920 515 L 1920 1080 L 0 1080 Z" fill="url(#ridgeMid)"/>',
  '<path d="M0 830 C 360 760, 680 815, 1020 755 C 1340 700, 1620 765, 1920 710 L 1920 1080 L 0 1080 Z" fill="url(#ridgeNear)"/>',
  '</svg>',
].join('');

export const AMBIENT_WALLPAPER_URI = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(
  AMBIENT_WALLPAPER_SVG
)}`;

interface HomeAppDescriptor {
  id: (typeof HOME_APP_ITEMS)[number];
  label: string;
  brandMark: BrandMarkName;
}

export function HomeScreen({ store }: HomeScreenProps): ReactElement {
  const { locale, focus, system, quickResume, activeModal, clockNowMs } = store;
  const modalOpen = activeModal !== null;
  const isIdle = focus.idleDimmed && !modalOpen;
  const phoneUrl = `http://${system.deviceIp}:8080`;

  const apps: readonly HomeAppDescriptor[] = [
    {
      id: 'app_sweettv',
      label: 'SWEET.TV',
      brandMark: 'live-tv',
    },
    {
      id: 'app_youtube',
      label: 'YouTube',
      brandMark: 'video-stream',
    },
    {
      id: 'app_cast',
      label: `${t(locale, 'cast.airplay')} / Cast`,
      brandMark: 'cast',
    },
    {
      id: 'app_settings',
      label: t(locale, 'settings.title'),
      brandMark: 'settings',
    },
  ];

  const networkIcon = system.networkKind === 'ethernet' ? 'ethernet' : 'wifi';

  return (
    <View
      style={{
        width: TV_WIDTH,
        height: TV_HEIGHT,
        backgroundColor: COLORS.canvas,
        overflow: 'hidden',
      }}
    >
      {/* CJ-1: Full-screen ambient atmospheric wallpaper */}
      <Image
        src={AMBIENT_WALLPAPER_URI}
        resizeMode="cover"
        style={{
          position: 'absolute',
          top: 0,
          left: 0,
          width: TV_WIDTH,
          height: TV_HEIGHT,
        }}
      />

      {/* Top atmospheric scrim (220px) */}
      <Image
        src={AMBIENT_TOP_SCRIM_URI}
        resizeMode="cover"
        style={{
          position: 'absolute',
          top: 0,
          left: 0,
          width: TV_WIDTH,
          height: 220,
        }}
      />

      {/* Bottom atmospheric scrim (560px) dissolving into #0B0D11 */}
      <Image
        src={AMBIENT_BOTTOM_SCRIM_URI}
        resizeMode="cover"
        style={{
          position: 'absolute',
          bottom: 0,
          left: 0,
          width: TV_WIDTH,
          height: 560,
        }}
      />

      {/* CJ-1: Quiet top-right clock + crisp vector Wi-Fi/Ethernet icon ONLY */}
      <View
        style={{
          position: 'absolute',
          top: SAFE_MARGIN_V,
          right: SAFE_MARGIN_H,
          flexDirection: 'row',
          alignItems: 'center',
          gap: 18,
          opacity: isIdle ? 0.82 : 1,
        }}
      >
        <Icon name={networkIcon} size={28} color={COLORS.textMuted} />
        <Text
          maxLines={1}
          style={{
            fontSize: 48,
            fontWeight: 400,
            color: COLORS.textPrimary,
          }}
        >
          {formatClockTime(clockNowMs)}
        </Text>
      </View>

      {/* Main lower-third stage: optional compact Quick Resume + 4 centered glass AppTiles */}
      <View
        style={{
          position: 'absolute',
          left: SAFE_MARGIN_H,
          right: SAFE_MARGIN_H,
          bottom: store.miniPlayerActive ? 340 : isIdle ? 24 : 76,
          alignItems: 'center',
          gap: 32,
          opacity: isIdle ? 0.28 : 1,
        }}
      >
        {/* KILL-2: Render compact continue pills ONLY when real quickResume items exist; never an empty box */}
        {!isIdle && quickResume.length > 0 ? (
          <View
            style={{
              flexDirection: 'row',
              alignItems: 'center',
              justifyContent: 'center',
              gap: 18,
            }}
          >
            {quickResume.slice(0, 2).map((cap, idx) => {
              const focused =
                !modalOpen && focus.zone === 'home_resume' && focus.index === idx;
              const appLabel = cap.appId === 'sweettv' ? 'SWEET.TV' : 'YouTube';
              const brand: BrandMarkName =
                cap.appId === 'sweettv' ? 'live-tv' : 'video-stream';
              const sectionLabel = getLocalizedSectionLabel(locale, cap.appId, cap.section);
              return (
                <FocusFrame
                  key={`${cap.appId}-${cap.focusKey}-${idx}`}
                  focused={focused}
                  borderRadius={RADII.pill}
                  padding={3}
                  ringWidth={3}
                >
                  <View
                    style={{
                      height: 60,
                      paddingHorizontal: 20,
                      borderRadius: RADII.pill,
                      backgroundColor: COLORS.cardGlass,
                      flexDirection: 'row',
                      alignItems: 'center',
                      gap: 14,
                    }}
                  >
                    <BrandMark name={brand} size={32} />
                    <Text
                      maxLines={1}
                      style={{
                        ...TYPOGRAPHY.chip,
                        fontSize: 21,
                        color: COLORS.textPrimary,
                      }}
                    >
                      {appLabel}
                    </Text>
                    <Text
                      maxLines={1}
                      style={{
                        ...TYPOGRAPHY.meta,
                        fontSize: 19,
                        color: COLORS.textMuted,
                      }}
                    >
                      {sectionLabel}
                    </Text>
                  </View>
                </FocusFrame>
              );
            })}
          </View>
        ) : null}

        {/* CJ-3: 4 centered glass-dark AppTiles with vector BrandMarks & focus-only labels */}
        <View
          style={{
            flexDirection: 'row',
            alignItems: 'flex-start',
            justifyContent: 'center',
            gap: 32,
          }}
        >
          {apps.map((app, idx) => {
            const focused =
              !modalOpen &&
              !isIdle &&
              focus.zone === 'home_apps' &&
              focus.index === idx;
            return (
              <AppTile
                key={app.id}
                label={app.label}
                brandMark={app.brandMark}
                surfaceColor={COLORS.cardGlass}
                ringColor={COLORS.focusRing}
                focused={focused}
                showLabelOnlyOnFocus={true}
                width={260}
                height={188}
              />
            );
          })}
        </View>
      </View>

      {/* CJ-2: Living 30s idle-fade corner QR (real scannable SVG QR encoding live Phone Remote URL) */}
      {isIdle ? (
        <View
          style={{
            position: 'absolute',
            left: SAFE_MARGIN_H,
            bottom: SAFE_MARGIN_V,
            backgroundColor: COLORS.cardGlass,
            borderRadius: RADII.xxl,
            padding: 16,
            alignItems: 'center',
            gap: 8,
          }}
        >
          <QrCode value={phoneUrl} size={168} caption={phoneUrl} />
        </View>
      ) : null}
    </View>
  );
}
