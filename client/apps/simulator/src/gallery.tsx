import React, { useEffect, useRef, useState } from 'react';
import { createRoot } from 'react-dom/client';
import { Image, Text, View, mountTvApp } from '@tvos/reconciler';
import { CanvasHostBridge } from '@tvos/reconciler/canvas';
import {
  AppTile,
  BRAND_MARK_NAMES,
  BrandMark,
  Button,
  COLORS,
  CSS_COLORS,
  EmptyState,
  FilterChipBar,
  HeroBanner,
  ICON_NAMES,
  Icon,
  LANGUAGE_CATALOG,
  ModalFrame,
  NavigationRail,
  PosterCard,
  QrCode,
  RADII,
  SAFE_MARGIN_H,
  SAFE_MARGIN_V,
  SettingsSplitList,
  SkeletonGrid,
  SkeletonHero,
  Snackbar,
  TV_HEIGHT,
  TV_WIDTH,
  TYPOGRAPHY,
  TextInput,
  TvArchiveTemplate,
  VideoCard,
  VodCinemaTemplate,
  getBrandMarkDataUri,
  getIconDataUri,
  getQrSvgDataUri,
  type IconName,
} from '@tvos/ui-kit';

type GallerySlide = 'primitives' | 'cinema' | 'epg' | 'settings' | 'states' | 'mobile';

const SLIDES: ReadonlyArray<{ id: GallerySlide; label: string; engine: string }> = [
  { id: 'primitives', label: '01 Primitives & Icons', engine: 'Canvas 1920x1080' },
  { id: 'cinema', label: '02 VOD Cinema (5-Col + Hero)', engine: 'Canvas 1920x1080' },
  { id: 'epg', label: '03 Split EPG + Archive', engine: 'Canvas 1920x1080' },
  { id: 'settings', label: '04 Settings (2-Col + 28 Lang)', engine: 'Canvas 1920x1080' },
  { id: 'states', label: '05 Skeleton / Empty / Video / Modal', engine: 'Canvas 1920x1080' },
  { id: 'mobile', label: '06 Phone Remote Primitives', engine: 'Web 390x844' },
];

/**
 * Generates rich, atmospheric photographic-style SVG poster/backdrop artwork
 * for the Wave 1 Kit Gallery (zero letter-box placeholders, zero "DEMO" text).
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
    `<path d="M0 ${Math.round(h * 0.68)} Q ${Math.round(w * 0.35)} ${Math.round(h * 0.52)} ${w} ${Math.round(h * 0.64)} L ${w} ${h} L 0 ${h} Z" fill="#0B0D11" opacity="0.55"/>` +
    `<path d="M0 ${Math.round(h * 0.78)} Q ${Math.round(w * 0.55)} ${Math.round(h * 0.68)} ${w} ${Math.round(h * 0.8)} L ${w} ${h} L 0 ${h} Z" fill="#0B0D11" opacity="0.72"/>` +
    `</svg>`;
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
}

const HERO_ART = makeScenicArtUri('#1B2845', '#274060', '#0B0D11', '#F59E0B', 1280, 720);
const POSTER_ARTS = [
  makeScenicArtUri('#2B1E3E', '#5B2C6F', '#0F172A', '#F59E0B', 400, 600),
  makeScenicArtUri('#0F2942', '#1B4F72', '#0B132B', '#38BDF8', 400, 600),
  makeScenicArtUri('#3B1D1E', '#7B241C', '#140B0C', '#FB7185', 400, 600),
  makeScenicArtUri('#12372A', '#1E5128', '#0B1410', '#34D399', 400, 600),
  makeScenicArtUri('#1E293B', '#334155', '#0B0D11', '#A8C7FA', 400, 600),
];
const VIDEO_ARTS = [
  makeScenicArtUri('#1A237E', '#283593', '#0B0D11', '#60A5FA', 640, 360),
  makeScenicArtUri('#4A148C', '#6A1B9A', '#0B0D11', '#F472B6', 640, 360),
  makeScenicArtUri('#004D40', '#00695C', '#0B0D11', '#34D399', 640, 360),
];

const GALLERY_RAIL_ITEMS = [
  { id: 'search', label: 'Поиск', iconName: 'search' as IconName },
  { id: 'channels', label: 'Каналы', iconName: 'tv' as IconName },
  { id: 'movies', label: 'Фильмы', iconName: 'movies' as IconName },
  { id: 'series', label: 'Сериалы', iconName: 'series' as IconName },
  { id: 'shows', label: 'Шоу', iconName: 'shows' as IconName },
  { id: 'continue', label: 'Продолжить', iconName: 'resume' as IconName },
  { id: 'favourites', label: 'Избранное', iconName: 'star' as IconName },
];

function Slide01Primitives(): React.ReactElement {
  const iconSubset = ICON_NAMES.slice(0, 32);
  const iconRows = [
    iconSubset.slice(0, 16),
    iconSubset.slice(16, 32),
  ];

  const swatches: ReadonlyArray<{ name: string; color: number; darkText?: boolean }> = [
    { name: 'canvas #0B0D11', color: COLORS.canvas },
    { name: 'canvasAlt #0E1117', color: COLORS.canvasAlt },
    { name: 'surface #161B24', color: COLORS.surface },
    { name: 'focusRing #FFFFFF', color: COLORS.focusRing, darkText: true },
    { name: 'accentIce #A8C7FA', color: COLORS.accentIce, darkText: true },
    { name: 'accentGold #FFC857', color: COLORS.accentGold, darkText: true },
    { name: 'green #34D399', color: COLORS.green, darkText: true },
    { name: 'destructive #EF4444', color: COLORS.destructive },
  ];

  return (
    <View
      style={{
        width: TV_WIDTH,
        height: TV_HEIGHT,
        backgroundColor: COLORS.canvas,
        paddingHorizontal: SAFE_MARGIN_H,
        paddingVertical: SAFE_MARGIN_V,
        gap: 22,
      }}
    >
      {/* Header & Token Swatches */}
      <View style={{ flexDirection: 'row', justifyContent: 'space-between', alignItems: 'center' }}>
        <View style={{ gap: 4 }}>
          <Text maxLines={1} style={{ ...TYPOGRAPHY.sectionTitle, fontSize: 32 }}>
            @tvos/ui-kit · Hybrid A+C Primitives (Latin + Кириллица)
          </Text>
          <Text maxLines={1} style={{ ...TYPOGRAPHY.meta, fontSize: 18 }}>
            CanvasBackend 1920x1080 · 100% Vector SVG Icons · Real Scannable QR · WCAG AA
          </Text>
        </View>
        <View style={{ flexDirection: 'row', gap: 10 }}>
          {swatches.map((sw) => (
            <View
              key={sw.name}
              style={{
                height: 36,
                paddingHorizontal: 12,
                borderRadius: RADII.pill,
                backgroundColor: sw.color,
                borderWidth: sw.color === COLORS.canvas || sw.color === COLORS.canvasAlt ? 1 : 0,
                borderColor: COLORS.inputBorder,
                justifyContent: 'center',
              }}
            >
              <Text
                maxLines={1}
                style={{
                  fontSize: 13,
                  fontWeight: 600,
                  color: sw.darkText ? COLORS.textDark : COLORS.textPrimary,
                }}
              >
                {sw.name}
              </Text>
            </View>
          ))}
        </View>
      </View>

      {/* Row 1: Vector Icons Grid (32 crisp SVG icons) */}
      <View
        style={{
          backgroundColor: COLORS.canvasAlt,
          borderRadius: RADII.xxl,
          paddingHorizontal: 22,
          paddingVertical: 16,
          gap: 12,
        }}
      >
        <Text maxLines={1} style={{ ...TYPOGRAPHY.cardTitle, fontSize: 20, color: COLORS.accentIce }}>
          Vector SVG Icons (Canvas Image data-URI — zero Unicode hacks)
        </Text>
        {iconRows.map((row, rIdx) => (
          <View key={rIdx} style={{ flexDirection: 'row', gap: 14, alignItems: 'center' }}>
            {row.map((name) => (
              <View
                key={name}
                style={{
                  width: 96,
                  height: 58,
                  borderRadius: RADII.md,
                  backgroundColor: COLORS.surface,
                  alignItems: 'center',
                  justifyContent: 'center',
                  gap: 4,
                }}
              >
                <Icon name={name} size={24} color={COLORS.textPrimary} />
                <Text maxLines={1} style={{ fontSize: 12, color: COLORS.textMuted }}>
                  {name}
                </Text>
              </View>
            ))}
          </View>
        ))}
      </View>

      {/* Row 2: AppTiles (BrandMarks + Focus-only label) & Real Scannable QR */}
      <View style={{ flexDirection: 'row', gap: 28, alignItems: 'flex-start' }}>
        <View style={{ gap: 12, flexGrow: 1 }}>
          <Text maxLines={1} style={{ ...TYPOGRAPHY.cardTitle, fontSize: 20, color: COLORS.accentIce }}>
            AppTile + BrandMarks (Unfocused hides label · Focused reveals label + white halo)
          </Text>
          <View style={{ flexDirection: 'row', gap: 20 }}>
            <AppTile label="Live TV" brandMark="live-tv" focused={true} width={220} height={154} />
            <AppTile label="Video Streams" brandMark="video-stream" focused={false} width={220} height={154} />
            <AppTile label="AirPlay / Cast" brandMark="cast" focused={false} width={220} height={154} />
            <AppTile label="Настройки" brandMark="settings" focused={false} width={220} height={154} />
          </View>
        </View>

        <View
          style={{
            backgroundColor: COLORS.surface,
            borderRadius: RADII.xxl,
            padding: 18,
            flexDirection: 'row',
            alignItems: 'center',
            gap: 20,
          }}
        >
          <QrCode value="http://192.168.2.2:18080/remote" size={160} />
          <View style={{ gap: 8, width: 250 }}>
            <Text maxLines={1} style={{ ...TYPOGRAPHY.cardTitle, fontSize: 22 }}>
              Real Scannable QR
            </Text>
            <Text maxLines={2} style={{ ...TYPOGRAPHY.meta, fontSize: 17 }}>
              Пульт в телефоне · http://192.168.2.2:18080/remote
            </Text>
            <View style={{ flexDirection: 'row', gap: 10 }}>
              {BRAND_MARK_NAMES.slice(4).map((bm) => (
                <BrandMark key={bm} name={bm} size={42} />
              ))}
            </View>
          </View>
        </View>
      </View>

      {/* Row 3: Buttons (All Variants) + FilterChipBar */}
      <View style={{ flexDirection: 'row', gap: 28, alignItems: 'center', justifyContent: 'space-between' }}>
        <View style={{ flexDirection: 'row', gap: 12, alignItems: 'center' }}>
          <Button label="Смотреть" icon="play" variant="primary" focused={true} />
          <Button label="С начала" icon="replay" variant="secondary" />
          <Button label="TV Guide" icon="guide" variant="ghost" />
          <Button label="Выйти" icon="power" variant="destructive" />
          <Button label="Disabled" variant="secondary" disabled={true} />
          <Button label="Загрузка" variant="secondary" loading={true} />
        </View>

        <FilterChipBar
          chips={[
            { id: 'all', label: 'Все' },
            { id: 'cinema', label: 'Кино' },
            { id: 'sport', label: 'Спорт' },
            { id: 'kids', label: 'Детям' },
          ]}
          activeId="all"
          focusedIndex={1}
          accentColor={COLORS.white}
        />
      </View>

      {/* Row 4: TextInputs (Idle / Focused / Error) + Snackbars */}
      <View style={{ flexDirection: 'row', gap: 20, alignItems: 'flex-start' }}>
        <TextInput value="" placeholder="Поиск фильмов и сериалов..." focused={false} width={380} />
        <TextInput value="Интерстеллар" focused={true} width={360} />
        <TextInput value="192.168.0.x" error="Неверный адрес сервера" width={360} />
        <View style={{ gap: 10, flexGrow: 1 }}>
          <Snackbar message="Язык изменён: Українська" tone="success" />
          <Snackbar message="Нет соединения с сетью" tone="error" actionLabel="Повтор" />
        </View>
      </View>
    </View>
  );
}

function Slide02Cinema(): React.ReactElement {
  const items = [
    { id: 'm1', title: 'Дюна: Часть вторая', metaText: '2024 · IMDb 8.6', badgeText: '4K', isFavourite: true, posterUri: POSTER_ARTS[0] },
    { id: 'm2', title: 'Интерстеллар', metaText: '2014 · IMDb 8.7', posterUri: POSTER_ARTS[1] },
    { id: 'm3', title: 'Оппенгеймер', metaText: '2023 · IMDb 8.3', posterUri: POSTER_ARTS[2] },
    { id: 'm4', title: 'Бегущий по лезвию', metaText: '2017 · IMDb 8.0', isFavourite: true, posterUri: POSTER_ARTS[3] },
    { id: 'm5', title: 'Начало', metaText: '2010 · IMDb 8.8', posterUri: POSTER_ARTS[4] },
  ];

  return (
    <VodCinemaTemplate
      railTitle="Cinema"
      railBrandMark="live-tv"
      railItems={GALLERY_RAIL_ITEMS}
      activeRailId="movies"
      railCollapsed={true}
      countText="248 фильмов"
      hero={{
        title: 'Дюна: Часть вторая',
        synopsis: 'Пол Атрейдес объединяется с фременами, чтобы отомстить заговорщикам, уничтожившим его семью.',
        metaText: '2024 · IMDb 8.6 · 166 мин',
        imageUri: HERO_ART,
        actions: [
          { id: 'watch', label: 'Смотреть', icon: 'play', variant: 'primary', focused: true },
          { id: 'start', label: 'С начала', icon: 'replay', variant: 'secondary' },
          { id: 'guide', label: 'Телепрограмма', icon: 'guide', variant: 'ghost' },
        ],
      }}
      chips={[
        { id: 'all', label: 'Все' },
        { id: 'scifi', label: 'Фантастика' },
        { id: 'drama', label: 'Драма' },
        { id: 'action', label: 'Боевики' },
        { id: 'comedy', label: 'Комедии' },
        { id: 'family', label: 'Семейные' },
      ]}
      activeChipId="all"
      items={items}
      focusedItemIndex={0}
    />
  );
}

function Slide03SplitEpg(): React.ReactElement {
  return (
    <TvArchiveTemplate
      railTitle="Live TV"
      railBrandMark="live-tv"
      railItems={GALLERY_RAIL_ITEMS}
      activeRailId="channels"
      railCollapsed={true}
      layoutMode="split"
      countText="142 канала"
      chips={[
        { id: 'all', label: 'Все каналы' },
        { id: 'news', label: 'Новости' },
        { id: 'cinema', label: 'Кино' },
        { id: 'sport', label: 'Спорт' },
        { id: 'kids', label: 'Детские' },
      ]}
      activeChipId="all"
      hero={{
        title: 'Вечерние новости · Прямой эфир',
        subtitle: '1+1 HD · 19:30–20:30',
        badgeText: 'LIVE',
        badgeActive: true,
        archiveLabel: 'Архив 7 дней',
        imageUri: HERO_ART,
        actions: [
          { id: 'watch', label: 'Смотреть', icon: 'play', variant: 'primary', accentColor: COLORS.accentIce },
          { id: 'start', label: 'С начала', icon: 'replay', variant: 'secondary' },
        ],
      }}
      items={[
        { id: 'c1', channelNumber: 1, title: '1+1 HD', programTitle: 'Вечерние новости', progressFraction: 0.62, archiveHours: 168 },
        { id: 'c2', channelNumber: 2, title: 'ICTV HD', programTitle: 'Факты недели', progressFraction: 0.35, archiveHours: 168 },
        { id: 'c3', channelNumber: 3, title: 'СТБ HD', programTitle: 'МастерШеф · Сезон 14', progressFraction: 0.8, archiveHours: 168 },
        { id: 'c4', channelNumber: 4, title: 'Новый канал', programTitle: 'Хто зверху?', progressFraction: 0.25, archiveHours: 72 },
        { id: 'c5', channelNumber: 5, title: '2+2 HD', programTitle: 'Лига Чемпионов · Обзор', progressFraction: 0.5, archiveHours: 72 },
        { id: 'c6', channelNumber: 6, title: 'Discovery HD', programTitle: 'Как это устроено', progressFraction: 0.18, archiveHours: 168 },
      ]}
      focusedItemIndex={0}
      epgTitle="Телепрограмма · Сегодня"
      epgPrograms={[
        { id: 'p1', timeLabel: '17:00', title: 'Документальный фильм: Планета Земля', status: 'expired', statusLabel: 'Истекло' },
        { id: 'p2', timeLabel: '18:30', title: 'Специальный репортаж', status: 'archive', statusLabel: 'Архив' },
        { id: 'p3', timeLabel: '19:30', title: 'Вечерние новости · Прямой эфир', status: 'live', statusLabel: 'В эфире' },
        { id: 'p4', timeLabel: '20:30', title: 'Кинопремьера: Начало', status: 'future', statusLabel: 'Скоро' },
        { id: 'p5', timeLabel: '22:45', title: 'Ночной выпуск новостей', status: 'future', statusLabel: 'Скоро' },
      ]}
      focusedProgramIndex={2}
    />
  );
}

function Slide04Settings(): React.ReactElement {
  return (
    <View
      style={{
        width: TV_WIDTH,
        height: TV_HEIGHT,
        backgroundColor: COLORS.canvas,
        justifyContent: 'center',
        alignItems: 'center',
      }}
    >
      <SettingsSplitList
        title="Настройки"
        subtitle="Option C · 2-Column Grouped Drill-Down · 28 Languages"
        categories={[
          { id: 'network', label: 'Сеть', iconName: 'wifi', valueSummary: 'Wi-Fi 5 ГГц' },
          { id: 'display', label: 'Экран и звук', iconName: 'volumeUp', valueSummary: 'HDMI · 1080p' },
          { id: 'language', label: 'Язык', iconName: 'language', valueSummary: 'Русский' },
          { id: 'accounts', label: 'Аккаунты', iconName: 'accounts', valueSummary: 'Подключено' },
          { id: 'power', label: 'Питание и CEC', iconName: 'power', valueSummary: 'Вкл' },
          { id: 'system', label: 'Система', iconName: 'settings', valueSummary: 'v2.4' },
        ]}
        activeCategoryId="language"
        focusedCategoryIndex={null}
        detailTitle="Язык интерфейса"
        detailSubtitle="28 языков · прокрутка вверх/вниз"
        options={LANGUAGE_CATALOG.map((l) => ({
          id: l.id,
          label: l.nativeName,
          subtitle: l.englishName,
          selected: l.id === 'ru',
        }))}
        focusedOptionIndex={5}
        maxVisibleOptions={8}
        width={1480}
        height={880}
      />
    </View>
  );
}

function Slide05States(): React.ReactElement {
  return (
    <View
      style={{
        width: TV_WIDTH,
        height: TV_HEIGHT,
        backgroundColor: COLORS.canvas,
        paddingHorizontal: SAFE_MARGIN_H,
        paddingVertical: SAFE_MARGIN_V,
        gap: 24,
      }}
    >
      <Text maxLines={1} style={{ ...TYPOGRAPHY.sectionTitle, fontSize: 30 }}>
        Loading Skeletons (0 Images) · Borderless VideoCards · EmptyState · NavigationRail Overlay
      </Text>

      {/* Top Row: SkeletonHero + Borderless VideoCards */}
      <View style={{ flexDirection: 'row', gap: 24 }}>
        <View style={{ width: 640, gap: 14 }}>
          <Text maxLines={1} style={{ ...TYPOGRAPHY.meta, color: COLORS.accentIce }}>
            SkeletonHero + SkeletonGrid (0 Image mounts)
          </Text>
          <SkeletonHero width={640} height={190} />
          <SkeletonGrid
            variant="poster"
            cols={3}
            rows={1}
            cardWidth={200}
            cardHeight={320}
            artHeight={250}
            gap={18}
          />
        </View>

        <View style={{ flexGrow: 1, gap: 14 }}>
          <Text maxLines={1} style={{ ...TYPOGRAPHY.meta, color: COLORS.accentIce }}>
            Borderless 16:9 VideoCards (Focused · Live · Fallback Vector Icon)
          </Text>
          <View style={{ flexDirection: 'row', gap: 20 }}>
            <VideoCard
              title="Космический телескоп Джеймса Уэбба: новые снимки"
              creator="Science Channel · 124K"
              thumbnailUri={VIDEO_ARTS[0]}
              badgeText="18:42"
              focused={true}
              cardWidth={340}
              cardHeight={290}
              thumbWidth={332}
              thumbHeight={186}
            />
            <VideoCard
              title="Прямой эфир: Ночной джаз 4K"
              creator="Live Radio"
              thumbnailUri={VIDEO_ARTS[1]}
              badgeText="LIVE"
              isLiveBadge={true}
              focused={false}
              cardWidth={340}
              cardHeight={290}
              thumbWidth={332}
              thumbHeight={186}
            />
            <VideoCard
              title="Видео без обложки (Vector Fallback)"
              creator="Media Library"
              badgeText="09:15"
              focused={false}
              cardWidth={340}
              cardHeight={290}
              thumbWidth={332}
              thumbHeight={186}
            />
          </View>

          <View style={{ flexDirection: 'row', gap: 24, flexGrow: 1 }}>
            <View
              style={{
                flexGrow: 1,
                backgroundColor: COLORS.canvasAlt,
                borderRadius: RADII.xxl,
                justifyContent: 'center',
              }}
            >
              <EmptyState
                icon="series"
                title="Ничего не найдено"
                subtitle="По выбранному фильтру сериалов пока нет"
                ctaLabel="Сбросить фильтр"
                ctaIcon="replay"
                ctaFocused={true}
              />
            </View>

            <NavigationRail
              title="Expanded Rail"
              brandMark="video-stream"
              items={GALLERY_RAIL_ITEMS.slice(0, 4)}
              activeId="movies"
              focusedIndex={2}
              collapsed={false}
              width={260}
            />
          </View>
        </View>
      </View>
    </View>
  );
}

function MobileWebPreview(): React.ReactElement {
  const [activeChip, setActiveChip] = useState('all');
  const chips = [
    { id: 'all', label: 'Все' },
    { id: 'news', label: 'Новости' },
    { id: 'cinema', label: 'Кино' },
    { id: 'sport', label: 'Спорт' },
    { id: 'kids', label: 'Детям' },
    { id: 'music', label: 'Музыка' },
  ];

  const groupedRows: ReadonlyArray<{ icon: IconName; label: string; value: string; dot?: string }> = [
    { icon: 'wifi', label: 'Сеть', value: 'Wi-Fi 5 ГГц', dot: CSS_COLORS.green },
    { icon: 'volumeUp', label: 'Звук', value: 'HDMI' },
    { icon: 'language', label: 'Язык', value: 'Русский' },
    { icon: 'accounts', label: 'Аккаунты', value: '2 активных' },
  ];

  return (
    <div
      style={{
        width: 390,
        height: 844,
        background: CSS_COLORS.canvasAlt,
        color: CSS_COLORS.textPrimary,
        borderRadius: 28,
        overflow: 'hidden',
        display: 'flex',
        flexDirection: 'column',
        justifyContent: 'space-between',
        boxShadow: '0 24px 64px rgba(0,0,0,0.6)',
      }}
    >
      {/* Top chrome strictly <= 25% of 844px (<= 210px) */}
      <div style={{ padding: '16px 16px 8px', display: 'flex', flexDirection: 'column', gap: 10 }}>
        <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between' }}>
          <div style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
            <img src={getBrandMarkDataUri('media-stick', 28)} width={28} height={28} alt="" />
            <span style={{ fontSize: 18, fontWeight: 700 }}>Media Stick</span>
          </div>
          <div style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
            <img src={getIconDataUri('wifi', CSS_COLORS.green, 18)} width={18} height={18} alt="" />
            <img src={getIconDataUri('power', CSS_COLORS.textMuted, 18)} width={18} height={18} alt="" />
          </div>
        </div>

        {/* High-contrast search input */}
        <div
          style={{
            height: 42,
            borderRadius: 12,
            background: CSS_COLORS.surface,
            border: `1.5px solid ${CSS_COLORS.inputBorder}`,
            padding: '0 12px',
            display: 'flex',
            alignItems: 'center',
            gap: 8,
          }}
        >
          <img src={getIconDataUri('search', CSS_COLORS.textMuted, 18)} width={18} height={18} alt="" />
          <span style={{ fontSize: 14, color: CSS_COLORS.textMuted }}>Поиск каналов и фильмов...</span>
        </div>

        {/* Single-row horizontal ChipBar with hidden scrollbars */}
        <div
          className="gallery-hide-scrollbar"
          style={{
            display: 'flex',
            flexWrap: 'nowrap',
            overflowX: 'auto',
            gap: 8,
            paddingBottom: 2,
          }}
        >
          {chips.map((c) => {
            const active = c.id === activeChip;
            return (
              <button
                key={c.id}
                type="button"
                onClick={() => setActiveChip(c.id)}
                style={{
                  flex: '0 0 auto',
                  height: 32,
                  padding: '0 14px',
                  borderRadius: 999,
                  border: 'none',
                  cursor: 'pointer',
                  fontSize: 13,
                  fontWeight: 600,
                  background: active ? CSS_COLORS.accentIce : CSS_COLORS.surface,
                  color: active ? CSS_COLORS.textDark : CSS_COLORS.textPrimary,
                }}
              >
                {c.label}
              </button>
            );
          })}
        </div>
      </div>

      {/* Middle: Grouped Settings Rows (iOS/M3 Icon · Label · Value >) + QR + Timeshift Sheet */}
      <div style={{ padding: '6px 16px', display: 'flex', flexDirection: 'column', gap: 14, flex: 1 }}>
        <div style={{ background: CSS_COLORS.surface, borderRadius: 16, overflow: 'hidden' }}>
          {groupedRows.map((row, idx) => (
            <div
              key={row.label}
              style={{
                height: 48,
                padding: '0 14px',
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'space-between',
                borderTop: idx > 0 ? '1px solid rgba(255,255,255,0.06)' : 'none',
              }}
            >
              <div style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
                <img src={getIconDataUri(row.icon, CSS_COLORS.accentIce, 18)} width={18} height={18} alt="" />
                <span style={{ fontSize: 15, fontWeight: 500 }}>{row.label}</span>
              </div>
              <div style={{ display: 'flex', alignItems: 'center', gap: 6 }}>
                {row.dot ? (
                  <span style={{ width: 8, height: 8, borderRadius: 4, background: row.dot }} />
                ) : null}
                <span style={{ fontSize: 14, color: CSS_COLORS.textMuted }}>{row.value}</span>
                <img src={getIconDataUri('chevronRight', CSS_COLORS.textDim, 16)} width={16} height={16} alt="" />
              </div>
            </div>
          ))}
        </div>

        {/* Now Playing Timeshift Card */}
        <div style={{ background: CSS_COLORS.surface, borderRadius: 18, padding: 14, display: 'flex', flexDirection: 'column', gap: 10 }}>
          <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between' }}>
            <div>
              <div style={{ fontSize: 15, fontWeight: 700 }}>Вечерние новости</div>
              <div style={{ fontSize: 12, color: CSS_COLORS.textMuted }}>1+1 HD · Далее: Кинопремьера</div>
            </div>
            <span style={{ display: 'flex', alignItems: 'center', gap: 5, fontSize: 12, fontWeight: 700, color: CSS_COLORS.accentSignal }}>
              <span style={{ width: 7, height: 7, borderRadius: 4, background: CSS_COLORS.accentSignal }} />
              LIVE
            </span>
          </div>
          <div style={{ height: 4, borderRadius: 2, background: 'rgba(255,255,255,0.14)', overflow: 'hidden' }}>
            <div style={{ width: '64%', height: '100%', background: CSS_COLORS.accentIce }} />
          </div>
          <div style={{ display: 'flex', gap: 8 }}>
            <button type="button" style={{ flex: 1, height: 36, borderRadius: 999, border: 'none', background: CSS_COLORS.elevated, color: CSS_COLORS.textPrimary, fontSize: 13, fontWeight: 600 }}>-15с</button>
            <button type="button" style={{ flex: 1, height: 36, borderRadius: 999, border: 'none', background: CSS_COLORS.accentIce, color: CSS_COLORS.textDark, fontSize: 13, fontWeight: 700 }}>С начала</button>
            <button type="button" style={{ flex: 1, height: 36, borderRadius: 999, border: 'none', background: CSS_COLORS.elevated, color: CSS_COLORS.textPrimary, fontSize: 13, fontWeight: 600 }}>+1м</button>
          </div>
        </div>

        {/* Compact Pairing QR + Action-Verb Buttons */}
        <div style={{ display: 'flex', alignItems: 'center', gap: 14, background: CSS_COLORS.surface, borderRadius: 16, padding: 12 }}>
          <img
            src={getQrSvgDataUri('http://192.168.2.2:18080/remote', 88)}
            width={88}
            height={88}
            style={{ borderRadius: 10 }}
            alt="QR"
          />
          <div style={{ display: 'flex', flexDirection: 'column', gap: 8, flex: 1 }}>
            <div style={{ fontSize: 14, fontWeight: 600 }}>Аккаунт подключён</div>
            <div style={{ display: 'flex', gap: 8 }}>
              <button type="button" style={{ height: 34, padding: '0 14px', borderRadius: 999, border: 'none', background: CSS_COLORS.elevated, color: CSS_COLORS.textPrimary, fontSize: 13, fontWeight: 600 }}>
                Обновить
              </button>
              <button type="button" style={{ height: 34, padding: '0 14px', borderRadius: 999, border: 'none', background: CSS_COLORS.destructive, color: '#FFFFFF', fontSize: 13, fontWeight: 600 }}>
                Выйти
              </button>
            </div>
          </div>
        </div>
      </div>

      {/* Bottom Tab Bar (Thumb Zone) */}
      <div
        style={{
          height: 64,
          background: CSS_COLORS.canvas,
          borderTop: '1px solid rgba(255,255,255,0.08)',
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'space-around',
        }}
      >
        {(
          [
            { id: 'watch', label: 'Смотреть', icon: 'tv', active: true },
            { id: 'remote', label: 'Пульт', icon: 'remote', active: false },
            { id: 'settings', label: 'Настройки', icon: 'settings', active: false },
          ] as const
        ).map((tab) => (
          <div key={tab.id} style={{ display: 'flex', flexDirection: 'column', alignItems: 'center', gap: 4 }}>
            <img
              src={getIconDataUri(tab.icon, tab.active ? CSS_COLORS.accentIce : CSS_COLORS.textMuted, 22)}
              width={22}
              height={22}
              alt=""
            />
            <span
              style={{
                fontSize: 11,
                fontWeight: 600,
                color: tab.active ? CSS_COLORS.accentIce : CSS_COLORS.textMuted,
              }}
            >
              {tab.label}
            </span>
          </div>
        ))}
      </div>
    </div>
  );
}

function CanvasSlideStage({ slide }: { slide: Exclude<GallerySlide, 'mobile'> }): React.ReactElement {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const bridgeRef = useRef<CanvasHostBridge | null>(null);
  const mountedRef = useRef<ReturnType<typeof mountTvApp> | null>(null);

  const renderElement = (s: Exclude<GallerySlide, 'mobile'>): React.ReactElement => {
    switch (s) {
      case 'primitives':
        return <Slide01Primitives />;
      case 'cinema':
        return <Slide02Cinema />;
      case 'epg':
        return <Slide03SplitEpg />;
      case 'settings':
        return <Slide04Settings />;
      case 'states':
        return <Slide05States />;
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
        background: '#0b0d11',
      }}
    />
  );
}

function GalleryApp(): React.ReactElement {
  const params = new URLSearchParams(window.location.search);
  const initialSlide = (params.get('slide') as GallerySlide | null) ?? 'primitives';
  const validInitial: GallerySlide = SLIDES.some((s) => s.id === initialSlide)
    ? initialSlide
    : 'primitives';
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
          background: '#06080c',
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
    <div style={{ minHeight: '100vh', display: 'flex', flexDirection: 'column', background: '#06080c' }}>
      <header
        style={{
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'space-between',
          padding: '10px 20px',
          background: '#0e1117',
          borderBottom: '1px solid rgba(255,255,255,0.08)',
          gap: 12,
          flexWrap: 'wrap',
        }}
      >
        <strong style={{ fontSize: 15, color: '#f5f7fa' }}>
          @tvos/ui-kit · Wave 1 Target-Engine Gallery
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
                  height: 32,
                  padding: '0 12px',
                  borderRadius: 999,
                  border: 'none',
                  cursor: 'pointer',
                  fontSize: 13,
                  fontWeight: 600,
                  background: active ? '#a8c7fa' : '#161b24',
                  color: active ? '#0b0d11' : '#f5f7fa',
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
          padding: 16,
        }}
      >
        {slide === 'mobile' ? <MobileWebPreview /> : <CanvasSlideStage slide={slide} />}
      </main>
    </div>
  );
}

// Keep unused imports referenced if needed
void ModalFrame;
void Image;
void PosterCard;

const rootEl = document.getElementById('root');
if (rootEl) {
  createRoot(rootEl).render(<GalleryApp />);
}
