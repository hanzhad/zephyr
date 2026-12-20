import React, { useEffect, useRef, useState } from 'react';
import { createRoot } from 'react-dom/client';
import { mountTvApp } from '@tvos/reconciler';
import { CanvasHostBridge } from '@tvos/reconciler/canvas';
import {
  AMBIENT_BACKDROP_LIGHT_URI,
  AppDock,
  AppPillNav,
  Box,
  ChannelListRow,
  EmptyState,
  FilterPills,
  GlassButton,
  GlassCard,
  GlassDrillCard,
  GlassModal,
  GlassSkeletonGrid,
  GlassSkeletonRow,
  GlassToast,
  ImageBox,
  LANGUAGE_CATALOG,
  LanguageSelector,
  PosterTile,
  QrPairingCard,
  RADII,
  SAFE_MARGIN,
  SPACING,
  Stack,
  TV_HEIGHT,
  TV_WIDTH,
  Text,
  TimelineScrubber,
  TvCatalogTemplate,
  TvLiveShellTemplate,
  TvOsHomeTemplate,
  TvOsSystemTemplate,
  VideoTile,
  getIconDataUri,
  type IconName,
} from '@tvos/ui-kit';

type GallerySlide = 'kit' | 'home' | 'live' | 'catalog' | 'system' | 'mobile';

const SLIDES: ReadonlyArray<{ id: GallerySlide; label: string; engine: string }> = [
  { id: 'kit', label: '01 Spatial UI Kit', engine: 'Canvas 1920x1080' },
  { id: 'home', label: '02 OS Home & AppDock', engine: 'Canvas 1920x1080' },
  { id: 'live', label: '03 Live TV & DrillCard', engine: 'Canvas 1920x1080' },
  { id: 'catalog', label: '04 Catalog (Poster & Video)', engine: 'Canvas 1920x1080' },
  { id: 'system', label: '05 System & Languages', engine: 'Canvas 1920x1080' },
  { id: 'mobile', label: '06 Phone Remote (390x844)', engine: 'Web 390x844' },
];

/**
 * Generates atmospheric scenic SVG artwork for the Spatial Frosted-Glass Kit Gallery.
 */
function makeScenicArtUri(
  c1: string,
  c2: string,
  c3: string,
  accent: string,
  w = 640,
  h = 960
): string {
  const svg =
    `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}">` +
    `<defs>` +
    `<linearGradient id="bg" x1="0%" y1="0%" x2="100%" y2="100%">` +
    `<stop offset="0%" stop-color="${c1}"/><stop offset="55%" stop-color="${c2}"/><stop offset="100%" stop-color="${c3}"/>` +
    `</linearGradient>` +
    `<radialGradient id="glow" cx="68%" cy="28%" r="55%">` +
    `<stop offset="0%" stop-color="${accent}" stop-opacity="0.55"/>` +
    `<stop offset="100%" stop-color="${accent}" stop-opacity="0"/>` +
    `</radialGradient>` +
    `</defs>` +
    `<rect width="${w}" height="${h}" fill="url(#bg)"/>` +
    `<rect width="${w}" height="${h}" fill="url(#glow)"/>` +
    `<circle cx="${Math.round(w * 0.72)}" cy="${Math.round(h * 0.28)}" r="${Math.round(Math.min(w, h) * 0.22)}" fill="${accent}" opacity="0.22"/>` +
    `<path d="M0 ${Math.round(h * 0.68)} Q ${Math.round(w * 0.35)} ${Math.round(h * 0.52)} ${w} ${Math.round(h * 0.64)} L ${w} ${h} L 0 ${h} Z" fill="#181C23" opacity="0.38"/>` +
    `<path d="M0 ${Math.round(h * 0.78)} Q ${Math.round(w * 0.55)} ${Math.round(h * 0.68)} ${w} ${Math.round(h * 0.8)} L ${w} ${h} L 0 ${h} Z" fill="#181C23" opacity="0.52"/>` +
    `</svg>`;
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
}

const BROADCAST_ART = makeScenicArtUri('#A6C4FD', '#405F91', '#181C23', '#FFFFFF', 1920, 1080);
const POSTER_ARTS = [
  makeScenicArtUri('#2B3A67', '#496A81', '#181C23', '#AAC7FF', 400, 600),
  makeScenicArtUri('#1B4F72', '#2E86C1', '#10131B', '#EBF5FB', 400, 600),
  makeScenicArtUri('#5B2C6F', '#8E44AD', '#181C23', '#F5EEF8', 400, 600),
  makeScenicArtUri('#145A32', '#27AE60', '#10131B', '#EAFAF1', 400, 600),
  makeScenicArtUri('#7E5109', '#D68910', '#181C23', '#FEF9E7', 400, 600),
];
const VIDEO_ARTS = [
  makeScenicArtUri('#1A3A6E', '#3E90FF', '#10131B', '#AAC7FF', 640, 360),
  makeScenicArtUri('#264778', '#405F91', '#10131B', '#F1F3FE', 640, 360),
  makeScenicArtUri('#0E4D45', '#15803D', '#10131B', '#D1FAE5', 640, 360),
  makeScenicArtUri('#4A235A', '#7D3C98', '#10131B', '#E8DAEF', 640, 360),
];

function Slide01SpatialKit(): React.ReactElement {
  return (
    <Box width={TV_WIDTH} height={TV_HEIGHT} overflow="hidden">
      <Box position="absolute" top={0} left={0} width={TV_WIDTH} height={TV_HEIGHT}>
        <ImageBox
          src={AMBIENT_BACKDROP_LIGHT_URI}
          width={TV_WIDTH}
          height={TV_HEIGHT}
          radius={0}
          resizeMode="cover"
        />
      </Box>

      <Box
        width={TV_WIDTH}
        height={TV_HEIGHT}
        padding={SAFE_MARGIN}
        flexDirection="column"
        justifyContent="space-between"
        gap={SPACING.lg}
      >
        {/* Top Row: Title, AppPillNav, GlassToast */}
        <Stack direction="row" align="center" justify="space-between" gap={SPACING.lg}>
          <Stack direction="column" gap={SPACING.xs}>
            <Text role="labelSm" tone="secondary" maxLines={1}>
              @tvos/ui-kit · Provider-Agnostic Spatial Primitives
            </Text>
            <Text role="headlineLg" tone="primary" maxLines={1}>
              Base UI Component Kit
            </Text>
          </Stack>

          <AppPillNav
            appName="Cinema App"
            appIcon="movies"
            items={[
              { id: 'featured', label: 'Featured' },
              { id: 'catalog', label: 'Catalog' },
              { id: 'live', label: 'Live' },
              { id: 'saved', label: 'Saved' },
            ]}
            activeId="featured"
            focusedIndex={0}
            showSearchButton
          />

          <GlassToast message="Added to Saved" tone="success" icon="bookmarkAdded" />
        </Stack>

        {/* Middle 3-Zone Spatial Grid */}
        <Stack direction="row" align="flex-start" gap={SPACING.xl} flexGrow={1}>
          {/* Left Zone: GlassDrillCard + FilterPills + ChannelListRow + GlassSkeletonRow */}
          <Stack direction="column" gap={SPACING.md} width={390}>
            <GlassDrillCard
              width={390}
              header={
                <FilterPills
                  items={[
                    { id: 'all', label: 'All' },
                    { id: 'cinema', label: 'Cinema' },
                    { id: 'live', label: 'Live' },
                    { id: 'sports', label: 'Sports' },
                  ]}
                  activeId="all"
                  compact
                />
              }
            >
              <ChannelListRow title="Horizon Live" icon="tv" />
              <ChannelListRow
                title="Stream Channel"
                icon="movies"
                programTitle="Alpine Echoes"
                timeRange="20:15 – 22:00"
                progress={0.66}
                focused
              />
              <ChannelListRow title="World Dispatch" icon="news" />
              <ChannelListRow title="Arena One" icon="sports" />
              <ChannelListRow title="Documentary Hub" icon="series" />
            </GlassDrillCard>

            <GlassSkeletonRow width={390} />
          </Stack>

          {/* Center Zone: GlassButton Hierarchy, PosterTile (2:3), VideoTile (16:9) */}
          <Stack direction="column" gap={SPACING.lg} flexGrow={1}>
            <GlassCard intensity="tonal" radius={RADII.xl} padding={SPACING.md}>
              <Stack direction="row" align="center" gap={SPACING.sm}>
                <GlassButton label="Primary Action" variant="primary" />
                <GlassButton label="Glass Tonal" variant="tonal" />
                <GlassButton label="Ghost" variant="ghost" />
                <GlassButton icon="star" variant="icon" width={48} />
                <GlassButton label="FocusHalo" variant="tonal" focused />
              </Stack>
            </GlassCard>

            <Stack direction="row" align="flex-start" gap={SPACING.xl}>
              <Stack direction="row" align="flex-start" gap={SPACING.lg}>
                <PosterTile
                  title="Alpine Peak"
                  posterUri={POSTER_ARTS[0]}
                  width={150}
                  focused={false}
                />
                <PosterTile
                  title="Featured Film"
                  subtitle="2026 · Drama · 4K"
                  posterUri={POSTER_ARTS[1]}
                  badge="4K"
                  width={160}
                  focused
                />
              </Stack>

              <Stack direction="column" gap={SPACING.md} flexGrow={1}>
                <Stack direction="row" align="flex-start" gap={SPACING.md}>
                  <VideoTile
                    title="Nordic Horizon"
                    thumbnailUri={VIDEO_ARTS[0]}
                    width={260}
                    focused={false}
                  />
                  <VideoTile
                    title="Fjord Chronicles"
                    subtitle="4K HDR · Documentary"
                    thumbnailUri={VIDEO_ARTS[1]}
                    durationLabel="42:18"
                    width={270}
                    focused
                  />
                </Stack>

                <AppDock
                  items={[
                    { id: 'sweettv', label: 'SWEET.TV', brandMark: 'live-tv' },
                    { id: 'youtube', label: 'YouTube', brandMark: 'video-stream' },
                    { id: 'settings', label: 'Settings', brandMark: 'settings' },
                  ]}
                  focusedIndex={0}
                  tileWidth={148}
                  tileHeight={112}
                />
              </Stack>
            </Stack>
          </Stack>

          {/* Right Zone: GlassModal + QrPairingCard */}
          <Stack direction="column" gap={SPACING.lg} width={420}>
            <GlassModal
              title="Audio & Subtitles"
              subtitle="Select spatial audio track and caption language for this stream."
              width={420}
              primaryAction={{ label: 'English · Atmos', focused: true }}
              secondaryActions={[{ id: 'orig', label: 'Original · 5.1', variant: 'tonal' }]}
            />

            <QrPairingCard
              title="Pair Companion"
              subtitle="Scan with phone camera"
              qrValue="http://192.168.2.2:18080/remote"
              pairingCode="ZPH-492"
              qrSize={88}
            />
          </Stack>
        </Stack>

        {/* Bottom Zone: TimelineScrubber */}
        <Stack direction="row" justify="center">
          <TimelineScrubber
            progress={0.42}
            elapsedLabel="28:14"
            durationLabel="1:04:50"
            width={920}
            ticks={[
              { id: 't1', position: 0.25 },
              { id: 't2', position: 0.65 },
            ]}
          />
        </Stack>
      </Box>
    </Box>
  );
}

function Slide02Home(): React.ReactElement {
  return (
    <TvOsHomeTemplate
      title="Zephyr OS"
      clockLabel="20:42"
      networkLabel="Living Room Wi-Fi"
      apps={[
        { id: 'sweettv', label: 'SWEET.TV', subtitle: 'Live TV & Cinema', brandMark: 'live-tv' },
        { id: 'youtube', label: 'YouTube', subtitle: '4K Streams', brandMark: 'video-stream' },
        { id: 'cast', label: 'AirPlay / Cast', subtitle: 'Ready', brandMark: 'cast' },
        { id: 'settings', label: 'Settings', subtitle: 'System & Audio', brandMark: 'settings' },
      ]}
      focusedAppIndex={0}
      resumePills={[
        { id: 'r1', label: 'Continue: Alpine Ski World Cup', focused: false },
        { id: 'r2', label: 'Resume: Fjord Chronicles', focused: false },
      ]}
      keycapHints={[
        { keyLabel: 'OK', actionLabel: 'Open App' },
        { keyLabel: 'MENU', actionLabel: 'Quick Settings' },
      ]}
      toast={{ message: 'Phone Remote Connected', tone: 'info', icon: 'remote' }}
    />
  );
}

function Slide03LiveTv(): React.ReactElement {
  return (
    <TvLiveShellTemplate
      appName="SWEET.TV"
      brandMark="live-tv"
      navItems={[
        { id: 'live', label: 'Live' },
        { id: 'movies', label: 'Movies' },
        { id: 'series', label: 'Series' },
        { id: 'saved', label: 'Saved' },
      ]}
      activeNavId="live"
      filters={[
        { id: 'all', label: 'All' },
        { id: 'news', label: 'News' },
        { id: 'cinema', label: 'Cinema' },
        { id: 'sports', label: 'Sports' },
      ]}
      activeFilterId="all"
      channels={[
        { id: 'c1', channelNumber: 1, title: '1+1 HD', programTitle: 'Evening News', timeRange: '19:30 – 20:30', progress: 0.62 },
        { id: 'c2', channelNumber: 2, title: 'Eurosport 1', programTitle: 'Alpine Ski World Cup', timeRange: '14:22 – 15:00', progress: 0.74 },
        { id: 'c3', channelNumber: 3, title: 'Discovery HD', programTitle: 'How It Works', timeRange: '20:00 – 21:00', progress: 0.35 },
        { id: 'c4', channelNumber: 4, title: 'Cinema Premier', programTitle: 'Alpine Echoes', timeRange: '20:15 – 22:00', progress: 0.48 },
        { id: 'c5', channelNumber: 5, title: 'National Geo', programTitle: 'Nordic Peaks', timeRange: '19:00 – 20:00', progress: 0.85 },
      ]}
      activeChannelId="c2"
      focusedChannelIndex={1}
      scrubber={{
        progress: 0.74,
        elapsedLabel: '14:22',
        durationLabel: '15:00',
        isLive: true,
      }}
      backdropSlot={
        <ImageBox
          src={BROADCAST_ART}
          width={TV_WIDTH}
          height={TV_HEIGHT}
          radius={0}
          resizeMode="cover"
        />
      }
    />
  );
}

function Slide04Catalog(): React.ReactElement {
  return (
    <TvCatalogTemplate
      appName="SWEET.TV"
      brandMark="live-tv"
      navItems={[
        { id: 'live', label: 'Live' },
        { id: 'movies', label: 'Movies' },
        { id: 'series', label: 'Series' },
        { id: 'saved', label: 'Saved' },
      ]}
      activeNavId="movies"
      filters={[
        { id: 'all', label: 'All' },
        { id: 'scifi', label: 'Sci-Fi' },
        { id: 'drama', label: 'Drama' },
        { id: 'action', label: 'Action' },
        { id: 'docs', label: 'Documentary' },
      ]}
      activeFilterId="all"
      tileVariant="poster"
      columns={5}
      focusedItemIndex={1}
      items={[
        { id: 'm1', title: 'Alpine Echoes', subtitle: '2026 · Drama · 4K', imageUri: POSTER_ARTS[0], badge: '4K' },
        { id: 'm2', title: 'Dune: Part Two', subtitle: '2024 · Sci-Fi · HDR', imageUri: POSTER_ARTS[1], badge: 'HDR', progress: 0.45 },
        { id: 'm3', title: 'Nordic Horizon', subtitle: '2025 · Documentary', imageUri: POSTER_ARTS[2] },
        { id: 'm4', title: 'Solaris', subtitle: '2023 · Mystery · 4K', imageUri: POSTER_ARTS[3] },
        { id: 'm5', title: 'Pacific Drift', subtitle: '2025 · Adventure', imageUri: POSTER_ARTS[4] },
      ]}
    />
  );
}

function Slide05System(): React.ReactElement {
  return (
    <Box width={TV_WIDTH} height={TV_HEIGHT} overflow="hidden">
      <Box position="absolute" top={0} left={0} width={TV_WIDTH} height={TV_HEIGHT}>
        <ImageBox
          src={AMBIENT_BACKDROP_LIGHT_URI}
          width={TV_WIDTH}
          height={TV_HEIGHT}
          radius={0}
          resizeMode="cover"
        />
      </Box>

      <TvOsSystemTemplate
        mode="settings"
        title="Zephyr OS Settings"
        subtitle="System Preferences · 28 Languages"
        categories={[
          { id: 'network', label: 'Network', icon: 'wifi', valuePreview: 'Wi-Fi 5 GHz' },
          { id: 'audio', label: 'Display & Audio', icon: 'volumeUp', valuePreview: 'HDMI · 4K' },
          { id: 'language', label: 'Language', icon: 'language', valuePreview: 'English' },
          { id: 'accounts', label: 'Accounts', icon: 'accounts', valuePreview: '2 Active' },
          { id: 'power', label: 'Power & CEC', icon: 'power', valuePreview: 'On' },
        ]}
        activeCategoryId="language"
        categoryFocusActive={false}
      >
        <Stack direction="column" gap={SPACING.lg}>
          <LanguageSelector
            options={LANGUAGE_CATALOG.slice(0, 6)}
            selectedId="en"
            focusedIndex={2}
          />
          <Stack direction="row" gap={SPACING.lg}>
            <GlassSkeletonGrid aspect="poster" columns={3} rows={1} tileWidth={130} />
            <EmptyState
              icon="search"
              title="No Saved Items"
              subtitle="Bookmark channels or films to see them here."
              actionLabel="Browse Live TV"
            />
          </Stack>
        </Stack>
      </TvOsSystemTemplate>
    </Box>
  );
}

function MobileWebPreview(): React.ReactElement {
  const [activeTab, setActiveTab] = useState<'Remote' | 'Guide' | 'Apps'>('Remote');
  const [muted, setMuted] = useState(false);
  const [playing, setPlaying] = useState(true);

  const glassStyle: React.CSSProperties = {
    background: 'rgba(255, 255, 255, 0.55)',
    backdropFilter: 'blur(24px)',
    WebkitBackdropFilter: 'blur(24px)',
    border: '1px solid rgba(255, 255, 255, 0.6)',
  };

  return (
    <div
      style={{
        width: 390,
        height: 844,
        borderRadius: 32,
        overflow: 'hidden',
        position: 'relative',
        display: 'flex',
        flexDirection: 'column',
        justifyContent: 'space-between',
        padding: '24px 20px',
        gap: 16,
        color: '#181C23',
        fontFamily: "'Plus Jakarta Sans', -apple-system, BlinkMacSystemFont, sans-serif",
        background:
          'radial-gradient(circle at 18% 12%, rgba(166, 196, 253, 0.62) 0%, transparent 52%), ' +
          'radial-gradient(circle at 86% 24%, rgba(221, 226, 243, 0.85) 0%, transparent 48%), ' +
          'linear-gradient(180deg, #F9F9FF 0%, #F1F3FE 46%, #DDE6FB 100%)',
        boxShadow: '0 24px 64px rgba(0, 0, 0, 0.45)',
      }}
    >
      {/* Top Bar (<= 14% height) */}
      <header style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 8 }}>
        <div
          style={{
            ...glassStyle,
            display: 'flex',
            alignItems: 'center',
            gap: 8,
            borderRadius: 999,
            padding: '8px 14px',
            boxShadow: '0 8px 20px rgba(24, 28, 35, 0.08)',
          }}
        >
          <span style={{ width: 8, height: 8, borderRadius: '50%', background: '#DE3730' }} />
          <span style={{ fontSize: 13, fontWeight: 600 }}>Living Room · Zephyr</span>
        </div>

        <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
          {(
            [
              {
                icon: (muted ? 'volumeUp' : 'mute') as IconName,
                label: 'Mute',
                color: muted ? '#005AB3' : '#181C23',
                onClick: () => setMuted((m) => !m),
              },
              {
                icon: 'keyboard' as IconName,
                label: 'Keyboard',
                color: '#181C23',
                onClick: () => {},
              },
              {
                icon: 'power' as IconName,
                label: 'Power',
                color: '#BA1A1A',
                onClick: () => {},
              },
            ]
          ).map((btn) => (
            <button
              key={btn.label}
              type="button"
              aria-label={btn.label}
              onClick={btn.onClick}
              style={{
                ...glassStyle,
                width: 44,
                height: 44,
                borderRadius: '50%',
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'center',
                cursor: 'pointer',
                boxShadow: '0 8px 20px rgba(24, 28, 35, 0.08)',
              }}
            >
              <img src={getIconDataUri(btn.icon, btn.color, 20)} width={20} height={20} alt="" />
            </button>
          ))}
        </div>
      </header>

      {/* Frosted Now Playing & Timeshift Card */}
      <section
        style={{
          ...glassStyle,
          borderRadius: 24,
          padding: 16,
          boxShadow: '0 14px 32px rgba(24, 28, 35, 0.1)',
        }}
      >
        <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 12 }}>
          <div style={{ minWidth: 0 }}>
            <div style={{ fontSize: 11, fontWeight: 700, textTransform: 'uppercase', letterSpacing: '0.06em', color: '#005AB3' }}>
              Now Playing · Live
            </div>
            <div style={{ fontSize: 18, fontWeight: 600, marginTop: 2, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
              Alpine Ski World Cup
            </div>
          </div>
          <div style={{ display: 'flex', alignItems: 'center', gap: 6, flexShrink: 0 }}>
            <button
              type="button"
              style={{
                borderRadius: 999,
                border: '1px solid rgba(255,255,255,0.7)',
                background: 'rgba(255,255,255,0.75)',
                padding: '6px 12px',
                fontSize: 12,
                fontWeight: 600,
                color: '#181C23',
                cursor: 'pointer',
              }}
            >
              -15s
            </button>
            <button
              type="button"
              style={{
                borderRadius: 999,
                border: '1px solid rgba(0, 90, 179, 0.35)',
                background: '#FFFFFF',
                padding: '6px 12px',
                fontSize: 12,
                fontWeight: 600,
                color: '#005AB3',
                cursor: 'pointer',
              }}
            >
              Live
            </button>
          </div>
        </div>
        <div style={{ display: 'flex', alignItems: 'center', gap: 10, marginTop: 12 }}>
          <span style={{ fontSize: 12, fontWeight: 600, color: '#414754' }}>14:22</span>
          <div style={{ flex: 1, height: 6, borderRadius: 999, background: 'rgba(255,255,255,0.65)', overflow: 'hidden' }}>
            <div style={{ width: '75%', height: '100%', borderRadius: 999, background: '#005AB3' }} />
          </div>
          <span style={{ fontSize: 12, fontWeight: 600, color: '#414754' }}>15:00</span>
        </div>
      </section>

      {/* Lower Thumb-Zone: Sculpted Frosted-Glass Squircle Touchpad + Controls */}
      <section style={{ display: 'flex', flexDirection: 'column', gap: 16 }}>
        <div
          style={{
            ...glassStyle,
            position: 'relative',
            height: 270,
            borderRadius: 28,
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'center',
            boxShadow: '0 20px 44px rgba(24, 28, 35, 0.12)',
          }}
        >
          <img
            src={getIconDataUri('chevronUp', '#414754', 26)}
            width={26}
            height={26}
            alt="Up"
            style={{ position: 'absolute', top: 18, left: '50%', transform: 'translateX(-50%)' }}
          />
          <img
            src={getIconDataUri('chevronDown', '#414754', 26)}
            width={26}
            height={26}
            alt="Down"
            style={{ position: 'absolute', bottom: 18, left: '50%', transform: 'translateX(-50%)' }}
          />
          <img
            src={getIconDataUri('chevronLeft', '#414754', 26)}
            width={26}
            height={26}
            alt="Left"
            style={{ position: 'absolute', left: 18, top: '50%', transform: 'translateY(-50%)' }}
          />
          <img
            src={getIconDataUri('chevronRight', '#414754', 26)}
            width={26}
            height={26}
            alt="Right"
            style={{ position: 'absolute', right: 18, top: '50%', transform: 'translateY(-50%)' }}
          />

          <button
            type="button"
            style={{
              width: 80,
              height: 80,
              borderRadius: '50%',
              border: '1px solid #FFFFFF',
              background: '#FFFFFF',
              color: '#181C23',
              fontSize: 16,
              fontWeight: 700,
              boxShadow: '0 12px 28px rgba(24, 28, 35, 0.14)',
              cursor: 'pointer',
            }}
          >
            OK
          </button>
        </div>

        {/* Primary Thumb Row */}
        <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 10 }}>
          <button
            type="button"
            aria-label="Back"
            style={{ ...glassStyle, width: 56, height: 48, borderRadius: 999, display: 'flex', alignItems: 'center', justifyContent: 'center', cursor: 'pointer' }}
          >
            <img src={getIconDataUri('back', '#181C23', 20)} width={20} height={20} alt="" />
          </button>
          <button
            type="button"
            aria-label="Home"
            style={{ ...glassStyle, width: 56, height: 48, borderRadius: 999, display: 'flex', alignItems: 'center', justifyContent: 'center', cursor: 'pointer' }}
          >
            <img src={getIconDataUri('home', '#181C23', 20)} width={20} height={20} alt="" />
          </button>
          <button
            type="button"
            aria-label="Play or Pause"
            onClick={() => setPlaying((p) => !p)}
            style={{ ...glassStyle, background: 'rgba(255,255,255,0.78)', width: 56, height: 48, borderRadius: 999, display: 'flex', alignItems: 'center', justifyContent: 'center', cursor: 'pointer' }}
          >
            <img src={getIconDataUri(playing ? 'pause' : 'play', '#005AB3', 20)} width={20} height={20} alt="" />
          </button>
          <div style={{ ...glassStyle, height: 48, borderRadius: 999, padding: '0 6px', display: 'flex', alignItems: 'center', gap: 4 }}>
            <button type="button" aria-label="Volume down" style={{ width: 44, height: 44, border: 'none', background: 'transparent', fontSize: 18, fontWeight: 700, color: '#181C23', cursor: 'pointer' }}>
              −
            </button>
            <span style={{ fontSize: 12, fontWeight: 600, color: '#414754' }}>Vol</span>
            <button type="button" aria-label="Volume up" style={{ width: 44, height: 44, border: 'none', background: 'transparent', fontSize: 18, fontWeight: 700, color: '#181C23', cursor: 'pointer' }}>
              +
            </button>
          </div>
        </div>

        {/* Floating Bottom Glass Tab Pill */}
        <nav
          style={{
            ...glassStyle,
            margin: '0 auto',
            display: 'inline-flex',
            alignItems: 'center',
            gap: 4,
            padding: 6,
            borderRadius: 999,
            boxShadow: '0 12px 28px rgba(24, 28, 35, 0.12)',
          }}
        >
          {(['Remote', 'Guide', 'Apps'] as const).map((tab) => {
            const active = tab === activeTab;
            return (
              <button
                key={tab}
                type="button"
                onClick={() => setActiveTab(tab)}
                style={{
                  border: 'none',
                  borderRadius: 999,
                  padding: '8px 20px',
                  fontSize: 13,
                  fontWeight: 600,
                  cursor: 'pointer',
                  background: active ? '#FFFFFF' : 'transparent',
                  color: active ? '#181C23' : '#414754',
                  boxShadow: active ? '0 2px 8px rgba(24,28,35,0.1)' : 'none',
                }}
              >
                {tab}
              </button>
            );
          })}
        </nav>
      </section>
    </div>
  );
}

function CanvasSlideStage({
  slide,
}: {
  slide: Exclude<GallerySlide, 'mobile'>;
}): React.ReactElement {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const bridgeRef = useRef<CanvasHostBridge | null>(null);
  const mountedRef = useRef<ReturnType<typeof mountTvApp> | null>(null);

  const renderElement = (s: Exclude<GallerySlide, 'mobile'>): React.ReactElement => {
    switch (s) {
      case 'kit':
        return <Slide01SpatialKit />;
      case 'home':
        return <Slide02Home />;
      case 'live':
        return <Slide03LiveTv />;
      case 'catalog':
        return <Slide04Catalog />;
      case 'system':
        return <Slide05System />;
    }
  };

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const bridge = new CanvasHostBridge({
      viewportWidth: TV_WIDTH,
      viewportHeight: TV_HEIGHT,
    });
    bridge.attachCanvas(canvas);
    bridgeRef.current = bridge;
    mountedRef.current = mountTvApp(renderElement(slide), bridge);

    return () => {
      mountedRef.current?.unmount();
      mountedRef.current = null;
      bridge.destroy();
      bridgeRef.current = null;
    };
  }, []);

  useEffect(() => {
    if (mountedRef.current) {
      mountedRef.current.update(renderElement(slide));
    }
  }, [slide]);

  return (
    <canvas
      ref={canvasRef}
      width={TV_WIDTH}
      height={TV_HEIGHT}
      data-testid="gallery-tv-canvas"
      style={{
        width: '100%',
        height: 'auto',
        maxWidth: 1920,
        aspectRatio: '16 / 9',
        display: 'block',
        background: '#F9F9FF',
        borderRadius: 16,
        boxShadow: '0 24px 64px rgba(0, 0, 0, 0.32)',
      }}
    />
  );
}

function GalleryApp(): React.ReactElement {
  const params = new URLSearchParams(window.location.search);
  const initialSlide = (params.get('slide') as GallerySlide | null) ?? 'kit';
  const validInitial: GallerySlide = SLIDES.some((s) => s.id === initialSlide)
    ? initialSlide
    : 'kit';
  const embed = params.get('embed') === '1';

  const [slide, setSlide] = useState<GallerySlide>(validInitial);

  const selectSlide = (next: GallerySlide) => {
    setSlide(next);
    const url = new URL(window.location.href);
    url.searchParams.set('slide', next);
    window.history.replaceState(null, '', url.toString());
  };

  if (embed) {
    return (
      <div
        style={{
          width: '100vw',
          minHeight: '100vh',
          background: '#EBEDF8',
          display: 'flex',
          justifyContent: 'center',
          alignItems: 'center',
        }}
      >
        {slide === 'mobile' ? <MobileWebPreview /> : <CanvasSlideStage slide={slide} />}
      </div>
    );
  }

  return (
    <div style={{ minHeight: '100vh', display: 'flex', flexDirection: 'column', background: '#EBEDF8' }}>
      <header
        style={{
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'space-between',
          padding: '12px 24px',
          background: 'rgba(255, 255, 255, 0.72)',
          backdropFilter: 'blur(24px)',
          borderBottom: '1px solid rgba(255, 255, 255, 0.8)',
          gap: 12,
          flexWrap: 'wrap',
        }}
      >
        <strong style={{ fontSize: 15, color: '#181C23' }}>
          @tvos/ui-kit · Zephyr Spatial Frosted-Glass Gallery
        </strong>
        <nav style={{ display: 'flex', gap: 8, flexWrap: 'wrap' }}>
          {SLIDES.map((s) => {
            const active = s.id === slide;
            return (
              <button
                key={s.id}
                type="button"
                onClick={() => selectSlide(s.id)}
                style={{
                  height: 34,
                  padding: '0 14px',
                  borderRadius: 999,
                  border: active ? '1px solid #005AB3' : '1px solid rgba(24, 28, 35, 0.12)',
                  cursor: 'pointer',
                  fontSize: 13,
                  fontWeight: 600,
                  background: active ? '#005AB3' : 'rgba(255, 255, 255, 0.7)',
                  color: active ? '#FFFFFF' : '#181C23',
                }}
              >
                {s.label}
              </button>
            );
          })}
        </nav>
      </header>

      <main
        style={{
          flex: 1,
          display: 'flex',
          justifyContent: 'center',
          alignItems: 'center',
          padding: 20,
        }}
      >
        {slide === 'mobile' ? <MobileWebPreview /> : <CanvasSlideStage slide={slide} />}
      </main>
    </div>
  );
}

const rootEl = document.getElementById('root');
if (rootEl) {
  createRoot(rootEl).render(<GalleryApp />);
}
