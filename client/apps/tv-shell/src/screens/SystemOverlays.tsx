import type { ReactElement } from 'react';
import { t } from '@tvos/protocol';
import {
  Box,
  COLORS,
  GlassButton,
  GlassDrillCard,
  GlassModal,
  GlassToast,
  Icon,
  QrPairingCard,
  RADII,
  SAFE_MARGIN_H,
  SAFE_MARGIN_V,
  SPACING,
  Stack,
  StatusRowCard,
  Surface,
  TV_HEIGHT,
  TV_WIDTH,
  Text,
  TvKeyboard,
  TvOsSystemTemplate,
  type ThemeMode,
} from '@tvos/ui-kit';
import type { TvShellStore } from '../hooks/useTvShellStore.js';
import { getAccountActionLabels } from '../utils/account-labels.js';
import { SettingsScreen } from './SettingsScreen.js';

export interface SystemOverlaysProps {
  store: TvShellStore;
  theme?: ThemeMode;
}

const SEARCH_PRESETS = ['Дюна', 'Кайдаша', 'Холостяк', 'Карпати', 'МастерШеф'] as const;

export function SystemOverlays({ store, theme = 'light' }: SystemOverlaysProps): ReactElement | null {
  const { activeModal, cast, locale, focus, system, toast, timeline, searchDraft } = store;

  if (!activeModal && cast.owner === 'shell' && !toast) {
    return null;
  }

  const phoneUrl = `http://${system.deviceIp}:8080`;
  const accountVerbs = getAccountActionLabels(locale);
  const netName =
    system.networkKind === 'ethernet'
      ? t(locale, 'home.networkEthernet')
      : t(locale, 'home.networkWifi');

  const cecSubtitle =
    system.cecState === 'on'
      ? t(locale, 'cec.stateOn')
      : system.cecState === 'standby'
        ? t(locale, 'cec.stateStandby')
        : t(locale, 'cec.stateUnknown');

  const signedInCount =
    (system.sweettvSignedIn ? 1 : 0) + (system.ytSignedIn ? 1 : 0);

  return (
    <Box
      position="absolute"
      top={0}
      left={0}
      width={TV_WIDTH}
      height={TV_HEIGHT}
    >
      {/* OS Settings (TvOsSystemTemplate mode="settings") */}
      {activeModal === 'settings' ? <SettingsScreen store={store} theme={theme} /> : null}

      {/* Power / HDMI-CEC Quick Menu (~400px GlassDrillCard inside TvOsSystemTemplate) */}
      {activeModal === 'cec' ? (
        <TvOsSystemTemplate
          mode="modal"
          title={t(locale, 'cec.title')}
          subtitle={cecSubtitle}
          modalWidth={480}
          modalAlign="left"
          theme={theme}
        >
          <GlassDrillCard width={400} theme={theme}>
            <Stack direction="column" gap={SPACING.sm}>
              <GlassButton
                label={t(locale, 'cec.standby')}
                variant={system.cecState === 'standby' ? 'primary' : 'tonal'}
                icon="power"
                focused={focus.modalIndex === 0}
                theme={theme}
              />
              <GlassButton
                label={t(locale, 'cec.wake')}
                variant={system.cecState === 'on' ? 'primary' : 'tonal'}
                icon="power"
                focused={focus.modalIndex === 1}
                theme={theme}
              />
              <GlassButton
                label={t(locale, 'cec.restart')}
                variant="secondary"
                icon="replay"
                focused={focus.modalIndex === 2}
                theme={theme}
              />
              <GlassButton
                label={t(locale, 'common.close')}
                variant="ghost"
                icon="close"
                focused={focus.modalIndex === 3}
                theme={theme}
              />
            </Stack>
          </GlassDrillCard>
        </TvOsSystemTemplate>
      ) : null}

      {/* Accounts Modal — zero competing Primary CTAs */}
      {activeModal === 'accounts' ? (
        <GlassModal
          title={t(locale, 'home.drawerAccounts')}
          subtitle={`${signedInCount}/2 · ${system.deviceIp}`}
          width={900}
          secondaryActions={[
            {
              id: 'close',
              label: t(locale, 'common.close'),
              icon: 'close',
              variant: 'ghost',
              focused: focus.modalIndex === 3,
            },
          ]}
          theme={theme}
        >
          <Stack direction="column" gap={SPACING.sm}>
            <StatusRowCard
              title="SWEET.TV"
              statusLabel={
                system.sweettvSignedIn
                  ? t(locale, 'common.signedIn')
                  : accountVerbs.notConnected
              }
              statusTone={system.sweettvSignedIn ? 'success' : 'warning'}
              icon="tv"
              actionLabel={
                system.sweettvSignedIn ? accountVerbs.signOut : accountVerbs.connect
              }
              actionVariant={system.sweettvSignedIn ? 'destructive' : 'tonal'}
              focused={focus.modalIndex === 0}
              theme={theme}
            />
            <StatusRowCard
              title="YouTube"
              statusLabel={
                system.ytSignedIn
                  ? t(locale, 'common.signedIn')
                  : accountVerbs.notConnected
              }
              statusTone={system.ytSignedIn ? 'success' : 'warning'}
              icon="video"
              actionLabel={
                system.ytSignedIn ? accountVerbs.signOut : accountVerbs.connect
              }
              actionVariant={system.ytSignedIn ? 'destructive' : 'tonal'}
              focused={focus.modalIndex === 1}
              theme={theme}
            />
            <StatusRowCard
              title={t(locale, 'onboarding.ytKeysWizard')}
              statusLabel={
                system.ytKeysConfigured
                  ? t(locale, 'onboarding.statusDone')
                  : t(locale, 'onboarding.statusTodo')
              }
              statusTone={system.ytKeysConfigured ? 'success' : 'warning'}
              icon="settings"
              actionLabel={t(locale, 'common.open')}
              actionVariant="secondary"
              focused={focus.modalIndex === 2}
              theme={theme}
            />
          </Stack>
        </GlassModal>
      ) : null}

      {/* Phone & Network Pairing Modal */}
      {activeModal === 'phone_network' ? (
        <GlassModal
          title={t(locale, 'home.drawerPhoneNetwork')}
          subtitle={`${netName} · ${system.deviceIp}`}
          width={860}
          secondaryActions={[
            {
              id: 'close',
              label: t(locale, 'common.close'),
              icon: 'close',
              variant: 'secondary',
              focused: true,
            },
          ]}
          theme={theme}
        >
          <QrPairingCard
            title={t(locale, 'home.drawerPhoneNetwork')}
            subtitle={`${netName} · ${system.deviceIp}`}
            qrValue={phoneUrl}
            urlLabel={phoneUrl}
            qrSize={196}
            theme={theme}
          />
        </GlassModal>
      ) : null}

      {/* Search Modal */}
      {activeModal === 'search_input' ? (
        <GlassModal
          title={t(locale, 'common.search')}
          subtitle={t(locale, 'sweettv.searchPrompt')}
          width={920}
          secondaryActions={[
            {
              id: 'close',
              label: t(locale, 'common.close'),
              icon: 'close',
              variant: 'ghost',
              focused: focus.modalIndex === 34,
            },
          ]}
          theme={theme}
        >
          <TvKeyboard
            value={searchDraft}
            placeholder={t(locale, 'sweettv.searchPrompt')}
            layout={locale === 'en' ? 'qwerty' : 'cyrillic'}
            presets={SEARCH_PRESETS}
            focusedPresetIndex={focus.modalIndex < 5 ? focus.modalIndex : -1}
            focusedRow={
              focus.modalIndex >= 5 && focus.modalIndex < 15 ? 0 : focus.modalIndex >= 15 && focus.modalIndex < 25 ? 1 : focus.modalIndex >= 25 && focus.modalIndex < 34 ? 2 : -1
            }
            focusedCol={
              focus.modalIndex >= 5 && focus.modalIndex < 15 ? focus.modalIndex - 5 : focus.modalIndex >= 15 && focus.modalIndex < 25 ? focus.modalIndex - 15 : focus.modalIndex >= 25 && focus.modalIndex < 34 ? focus.modalIndex - 25 : -1
            }
            submitLabel={t(locale, 'common.search')}
            theme={theme}
          />
        </GlassModal>
      ) : null}

      {/* Player Info Modal */}
      {activeModal === 'player_info' ? (
        <GlassModal
          title={timeline.effectiveSnapshot.title ?? t(locale, 'common.info')}
          subtitle={
            timeline.resolved.currentProgram?.subtitle ??
            `${timeline.effectiveSnapshot.mode.toUpperCase()} · ${timeline.effectiveSnapshot.abrCap ?? '1080p'}`
          }
          width={860}
          secondaryActions={[
            {
              id: 'close',
              label: t(locale, 'common.close'),
              icon: 'close',
              variant: 'secondary',
              focused: true,
            },
          ]}
          theme={theme}
        >
          {timeline.resolved.currentProgram?.title ? (
            <Text role="bodyLg" tone="primary" theme={theme} maxLines={3}>
              {timeline.resolved.currentProgram.title}
            </Text>
          ) : null}
        </GlassModal>
      ) : null}

      {/* Cast / AirPlay / Miracast / Standby Overlay */}
      {cast.owner !== 'shell' ? (
        <GlassModal
          title={t(locale, 'cast.nowOnScreen', {
            source:
              cast.owner === 'airplay'
                ? t(locale, 'cast.airplay')
                : cast.owner === 'miracast'
                  ? t(locale, 'cast.miracast')
                  : cast.owner === 'webapp'
                    ? `${t(locale, 'cast.webapp')} (${cast.appName ?? 'web'})`
                    : t(locale, 'cec.stateStandby'),
          })}
          subtitle={cast.deviceName ?? t(locale, 'cast.miracastHint')}
          width={900}
          primaryAction={{
            label: t(locale, 'cast.returnToShell'),
            icon: 'back',
            focused: true,
          }}
          theme={theme}
        >
          <Stack direction="column" align="center" gap={SPACING.lg}>
            <Icon name="cast" size={44} color={COLORS.primary} />

            {cast.pinCode ? (
              <Surface
                level="solid"
                theme={theme}
                radius={RADII.xl}
                paddingHorizontal={SPACING.xl}
                paddingVertical={SPACING.md}
              >
                <Text role="displayMd" tone="accent" theme={theme} maxLines={1}>
                  {t(locale, 'cast.airplayPin', { pin: cast.pinCode })}
                </Text>
              </Surface>
            ) : null}

            {cast.owner === 'miracast' && cast.deviceName ? (
              <Text role="bodyLg" tone="secondary" theme={theme} maxLines={2}>
                {t(locale, 'cast.miracastHint')}
              </Text>
            ) : null}
          </Stack>
        </GlassModal>
      ) : null}

      {/* Top-Right Floating Frosted-Glass Toast HUD */}
      {toast ? (
        <Box position="absolute" top={SAFE_MARGIN_V} right={SAFE_MARGIN_H}>
          <GlassToast
            message={toast.message}
            tone={toast.tone === 'error' ? 'error' : 'info'}
            theme={theme}
          />
        </Box>
      ) : null}
    </Box>
  );
}
