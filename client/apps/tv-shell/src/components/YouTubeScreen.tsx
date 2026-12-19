import type { ReactElement } from 'react';
import { Text, View } from '@tvos/reconciler';
import { formatDurationMs, sanitizeOnboardingInput, t } from '@tvos/protocol';
import {
  Button,
  Icon,
  QrCode,
  RADII,
  TYPOGRAPHY,
  VideoStreamsTemplate,
  type IconName,
  type NavigationRailItem,
  type VideoStreamItem,
  type VideoStreamStateCardModel,
} from '@tvos/ui-kit';
import {
  YOUTUBE_SECTIONS,
  type FocusState,
  type YouTubeSectionId,
} from '../focus-engine.js';
import type { TvShellStore } from '../hooks/useTvShellStore.js';
import { COLORS } from '../theme.js';

export interface YouTubeScreenProps {
  store: TvShellStore;
}

const YT_SECTION_KEYS: Record<YouTubeSectionId, Parameters<typeof t>[1]> = {
  recommendations: 'youtube.sectionRecommendations',
  subscriptions: 'youtube.sectionSubscriptions',
  watch_later: 'youtube.sectionWatchLater',
  history: 'youtube.sectionHistory',
  playlists: 'youtube.sectionPlaylists',
  trending: 'youtube.sectionTrending',
  search: 'youtube.sectionSearch',
};

const YT_SECTION_ICONS: Record<YouTubeSectionId, IconName> = {
  recommendations: 'home',
  subscriptions: 'subscriptions',
  watch_later: 'watchLater',
  history: 'history',
  playlists: 'playlists',
  trending: 'trending',
  search: 'search',
};

export function YouTubeScreen({ store }: YouTubeScreenProps): ReactElement {
  const {
    locale,
    focus,
    system,
    onboardingDocs,
    youtubeItems,
    youtubeChips,
    youtubeFilter,
    youtubePendingFilter,
    youtubeQuery,
    youtubeNavStack,
    youtubeStateCard,
    youtubeLoading,
    youtubeSettling,
    miniPlayerActive,
  } = store;

  const activeModalOpen = store.activeModal !== null;
  const isFocused = (zone: FocusState['zone'], index: number): boolean =>
    !activeModalOpen && focus.zone === zone && focus.index === index;

  const railFocused = !activeModalOpen && focus.zone === 'youtube_rail';

  const activeProfile =
    system.ytProfiles?.find((p) => p.id === system.activeYtProfileId) ??
    system.ytProfiles?.[0] ??
    null;

  const currentFolder = youtubeNavStack[youtubeNavStack.length - 1];

  const rawKeysDoc =
    onboardingDocs.find(
      (doc) => doc.service === 'youtube' && doc.flow === 'keys'
    ) ?? null;
  const keysDoc = rawKeysDoc ? sanitizeOnboardingInput(rawKeysDoc) : null;

  const stateCard: VideoStreamStateCardModel | null = (() => {
    switch (youtubeStateCard) {
      case 'none':
        return null;
      case 'need_key':
        return {
          title: t(locale, 'youtube.needKeyTitle'),
          subtitle: t(locale, 'youtube.needKeySub'),
          ctaLabel: t(locale, 'onboarding.ytKeysWizard'),
          ctaFocused: isFocused('youtube_empty', 0),
        };
      case 'sign_in':
        return {
          title: t(locale, 'youtube.signInTitle'),
          subtitle: t(locale, 'youtube.signInSub'),
          ctaLabel: t(locale, 'common.signIn'),
          ctaFocused: isFocused('youtube_empty', 0),
        };
      case 'no_channel':
        return {
          title: t(locale, 'youtube.noChannelTitle'),
          subtitle: t(locale, 'youtube.noChannelSub'),
          ctaLabel: t(locale, 'common.retry'),
          ctaFocused: isFocused('youtube_empty', 0),
        };
      case 'error':
        return {
          title: t(locale, 'youtube.errorTitle'),
          ctaLabel: t(locale, 'common.retry'),
          ctaFocused: isFocused('youtube_empty', 0),
        };
      default:
        return {
          title: t(locale, 'youtube.emptyTitle'),
          ctaLabel: t(locale, 'common.retry'),
          ctaFocused: isFocused('youtube_empty', 0),
        };
    }
  })();

  const renderKeyWizardCard = (): ReactElement => {
    const ctaFocused = isFocused('youtube_empty', 0);
    const phoneUrl = `http://${system.deviceIp}:8080`;
    const kickerText = keysDoc?.kicker?.tv ?? t(locale, 'onboarding.ytKeysDesc');
    const hintText = keysDoc?.hint?.tv ?? t(locale, 'onboarding.secretBlocked');
    const steps = keysDoc?.steps ?? [];
    const checklistItems = keysDoc?.items ?? [];

    return (
      <View
        style={{
          flexGrow: 1,
          flexDirection: 'row',
          alignItems: 'center',
          justifyContent: 'space-between',
          paddingHorizontal: 16,
          paddingVertical: 16,
          gap: 48,
        }}
      >
        <View
          style={{
            flexGrow: 1,
            flexShrink: 1,
            flexDirection: 'column',
            justifyContent: 'center',
            gap: 18,
          }}
        >
          <View style={{ gap: 6 }}>
            <Text
              maxLines={1}
              style={{
                ...TYPOGRAPHY.meta,
                color: COLORS.accentIce,
                fontWeight: 700,
              }}
            >
              {kickerText}
            </Text>
            <Text
              maxLines={1}
              style={{
                ...TYPOGRAPHY.heroTitle,
                fontSize: 38,
              }}
            >
              {t(locale, 'youtube.needKeyTitle')}
            </Text>
            <Text
              maxLines={2}
              style={{ ...TYPOGRAPHY.body, color: COLORS.textMuted }}
            >
              {keysDoc?.title.tv ?? t(locale, 'youtube.needKeySub')}
            </Text>
          </View>

          {steps.length > 0 ? (
            <View style={{ flexDirection: 'column', gap: 10 }}>
              {steps.slice(0, 4).map((st, idx) => {
                const done =
                  keysDoc !== null &&
                  (idx < keysDoc.step || keysDoc.state === 'done');
                const active = keysDoc !== null && idx === keysDoc.step && !done;
                const stepIcon: IconName = done
                  ? 'check'
                  : active
                    ? 'play'
                    : 'clock';
                const stepColor = done
                  ? COLORS.green
                  : active
                    ? COLORS.accentIce
                    : COLORS.textMuted;

                return (
                  <View
                    key={st.id}
                    style={{
                      height: 48,
                      paddingHorizontal: 16,
                      borderRadius: RADII.lg,
                      backgroundColor: active
                        ? COLORS.surfaceHover
                        : COLORS.transparent,
                      flexDirection: 'row',
                      justifyContent: 'space-between',
                      alignItems: 'center',
                      gap: 16,
                    }}
                  >
                    <View
                      style={{
                        flexDirection: 'row',
                        alignItems: 'center',
                        gap: 12,
                        flexShrink: 1,
                      }}
                    >
                      <Icon name={stepIcon} size={20} color={stepColor} />
                      <Text
                        maxLines={1}
                        style={{
                          ...TYPOGRAPHY.cardTitle,
                          fontSize: 22,
                          color:
                            active || done
                              ? COLORS.textPrimary
                              : COLORS.textMuted,
                        }}
                      >
                        {`${idx + 1}. ${st.tv}`}
                      </Text>
                    </View>
                    <Text
                      maxLines={1}
                      style={{
                        ...TYPOGRAPHY.meta,
                        fontWeight: 700,
                        color: stepColor,
                      }}
                    >
                      {done
                        ? t(locale, 'onboarding.statusDone')
                        : active
                          ? t(locale, 'onboarding.statusNow')
                          : t(locale, 'onboarding.statusTodo')}
                    </Text>
                  </View>
                );
              })}
            </View>
          ) : (
            <View
              style={{
                flexDirection: 'row',
                alignItems: 'center',
                gap: 12,
                paddingVertical: 8,
              }}
            >
              <Icon name="remote" size={22} color={COLORS.accentIce} />
              <Text
                maxLines={1}
                style={{ ...TYPOGRAPHY.body, color: COLORS.accentIce }}
              >
                {phoneUrl}
              </Text>
            </View>
          )}

          {checklistItems.length > 0 ? (
            <View style={{ flexDirection: 'row', gap: 12 }}>
              {checklistItems.map((item) => {
                const isOk = item.s === 'ok';
                const itemColor = isOk ? COLORS.green : COLORS.textMuted;
                return (
                  <View
                    key={item.id}
                    style={{
                      height: 38,
                      paddingHorizontal: 14,
                      borderRadius: RADII.pill,
                      backgroundColor: isOk
                        ? COLORS.accentIceSoft
                        : COLORS.surface,
                      flexDirection: 'row',
                      alignItems: 'center',
                      gap: 8,
                    }}
                  >
                    <Icon
                      name={isOk ? 'check' : 'clock'}
                      size={16}
                      color={itemColor}
                    />
                    <Text
                      maxLines={1}
                      style={{
                        ...TYPOGRAPHY.meta,
                        fontSize: 18,
                        color: itemColor,
                      }}
                    >
                      {item.label}
                    </Text>
                  </View>
                );
              })}
            </View>
          ) : null}

          <View
            style={{
              flexDirection: 'row',
              alignItems: 'center',
              gap: 24,
              paddingVertical: 4,
            }}
          >
            <Button
              label={t(locale, 'onboarding.ytKeysWizard')}
              icon="settings"
              variant="primary"
              size="lg"
              focused={ctaFocused}
              accentColor={COLORS.white}
            />
            <Text
              maxLines={1}
              style={{ ...TYPOGRAPHY.meta, color: COLORS.textMuted }}
            >
              {hintText}
            </Text>
          </View>
        </View>

        <View
          style={{
            width: 224,
            alignItems: 'center',
            justifyContent: 'center',
          }}
        >
          <QrCode value={phoneUrl} size={192} caption={phoneUrl} />
        </View>
      </View>
    );
  };

  const railItems: NavigationRailItem[] = YOUTUBE_SECTIONS.map((sec) => ({
    id: sec,
    label: t(locale, YT_SECTION_KEYS[sec]),
    iconName: YT_SECTION_ICONS[sec],
  }));

  const streamItems: VideoStreamItem[] = youtubeItems.map((item) => {
    const badgeText = item.isLive
      ? t(locale, 'youtube.kindLive')
      : item.kind === 'youtube_playlist'
        ? t(locale, 'youtube.kindPlaylist')
        : item.kind === 'youtube_channel'
          ? t(locale, 'youtube.kindChannel')
          : item.durationMs
            ? formatDurationMs(item.durationMs)
            : undefined;
    return {
      id: item.id,
      title: item.title,
      subtitle: item.subtitle,
      creator: item.channelTitle ?? item.subtitle ?? '',
      thumbnailUri: item.posterUri || undefined,
      badgeText,
      isLiveBadge: Boolean(item.isLive),
    };
  });

  const profileName = activeProfile?.name ?? t(locale, 'common.signIn');

  return (
    <VideoStreamsTemplate
      railTitle={t(locale, 'youtube.title')}
      railBrandMark="video-stream"
      railItems={railItems}
      activeRailId={focus.youtubeSection}
      focusedRailIndex={railFocused ? focus.index : null}
      railCollapsed={true}
      headerActions={[
        {
          id: 'search',
          icon: 'search',
          label: youtubeQuery
            ? `${t(locale, 'common.search')}: ${youtubeQuery}`
            : `${t(locale, 'common.search')} · ${t(locale, YT_SECTION_KEYS[focus.youtubeSection])}`,
        },
      ]}
      profile={{
        name: profileName,
        avatarColor: activeProfile?.avatarColor,
      }}
      folderBreadcrumb={currentFolder?.title ?? null}
      focusedHeaderIndex={
        !activeModalOpen && focus.zone === 'youtube_header' ? focus.index : null
      }
      statusText={
        youtubeLoading || youtubeSettling
          ? t(locale, 'common.loading')
          : youtubeStateCard === 'none'
            ? `${youtubeItems.length}`
            : undefined
      }
      chips={youtubeChips}
      activeChipId={youtubePendingFilter ?? youtubeFilter}
      focusedChipIndex={
        !activeModalOpen && focus.zone === 'youtube_chips' ? focus.index : null
      }
      items={streamItems}
      focusedItemIndex={
        !activeModalOpen && focus.zone === 'youtube_grid' ? focus.index : null
      }
      scrollRow={focus.gridScrollRow}
      miniPlayerActive={miniPlayerActive}
      loading={youtubeLoading}
      settling={youtubeSettling}
      loadingText={t(locale, 'common.loading')}
      stateCard={stateCard}
      renderStateCard={
        youtubeStateCard === 'need_key' ? renderKeyWizardCard : undefined
      }
      emptyState={{
        icon: 'film',
        title: t(locale, 'youtube.emptyTitle'),
        ctaLabel: t(locale, 'common.retry'),
        ctaFocused: isFocused('youtube_empty', 0),
      }}
      accentColor={COLORS.white}
      accentSoftColor={COLORS.accentIceSoft}
    />
  );
}
