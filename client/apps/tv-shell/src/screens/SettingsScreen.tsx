import type { ReactElement } from 'react';
import { t } from '@tvos/protocol';
import {
  GlassButton,
  LANGUAGE_CATALOG,
  LanguageSelector,
  OptionRow,
  QrPairingCard,
  SPACING,
  Stack,
  StatusDot,
  StatusRowCard,
  Text,
  TvOsSystemTemplate,
  resolveLanguageOption,
  type SettingsCategoryItem,
  type ThemeMode,
} from '@tvos/ui-kit';
import type { TvShellStore } from '../hooks/useTvShellStore.js';
import { getAccountActionLabels } from '../utils/account-labels.js';

export interface SettingsScreenProps {
  store: TvShellStore;
  theme?: ThemeMode;
}

type SettingsCategoryId =
  | 'language'
  | 'audio'
  | 'quality'
  | 'accounts'
  | 'power'
  | 'network';

export function SettingsScreen({ store, theme = 'light' }: SettingsScreenProps): ReactElement {
  const { locale, selectedLanguageId, focus, system } = store;

  const activeLang = resolveLanguageOption(selectedLanguageId);
  const actions = getAccountActionLabels(locale);
  const phoneUrl = `http://${system.deviceIp}:8080`;

  const cecStatusText =
    system.cecState === 'on'
      ? t(locale, 'cec.stateOn')
      : system.cecState === 'standby'
        ? t(locale, 'cec.stateStandby')
        : t(locale, 'cec.stateUnknown');

  const netName =
    system.networkKind === 'ethernet'
      ? t(locale, 'home.networkEthernet')
      : t(locale, 'home.networkWifi');

  const activeCategoryId: SettingsCategoryId = (() => {
    if (focus.langPickerOpen || focus.modalIndex === 0) return 'language';
    if (focus.modalIndex === 1 || focus.modalIndex === 2) return 'audio';
    if (focus.modalIndex >= 3 && focus.modalIndex <= 5) return 'quality';
    if (focus.modalIndex >= 6 && focus.modalIndex <= 8) return 'accounts';
    if (focus.modalIndex === 9 || focus.modalIndex === 10) return 'power';
    return 'network';
  })();

  const signedInCount =
    (system.sweettvSignedIn ? 1 : 0) + (system.ytSignedIn ? 1 : 0);

  const categories: SettingsCategoryItem[] = [
    {
      id: 'language',
      label: t(locale, 'settings.language'),
      icon: 'language',
      valuePreview: activeLang.nativeName,
    },
    {
      id: 'audio',
      label: t(locale, 'settings.audioOutput'),
      icon: 'volumeUp',
      valuePreview:
        system.audioOut === 'hdmi'
          ? t(locale, 'settings.audioHdmi')
          : t(locale, 'settings.audioHeadphones'),
    },
    {
      id: 'quality',
      label: t(locale, 'settings.qualityCap'),
      icon: 'tv',
      valuePreview:
        system.qualityCap === '720p'
          ? t(locale, 'settings.quality720')
          : system.qualityCap === '1080p'
            ? t(locale, 'settings.quality1080')
            : t(locale, 'settings.qualityUnlimited'),
    },
    {
      id: 'accounts',
      label: t(locale, 'home.drawerAccounts'),
      icon: 'accounts',
      valuePreview: `${signedInCount}/2`,
    },
    {
      id: 'power',
      label: t(locale, 'cec.title'),
      icon: 'power',
      valuePreview: cecStatusText,
    },
    {
      id: 'network',
      label: t(locale, 'home.drawerPhoneNetwork'),
      icon: system.networkKind === 'ethernet' ? 'ethernet' : 'wifi',
      valuePreview: system.deviceIp,
    },
  ];

  const focusedCategoryIndex =
    !focus.langPickerOpen && focus.modalIndex === 0
      ? 0
      : !focus.langPickerOpen && activeCategoryId === 'network'
        ? 5
        : -1;

  const renderDetailPane = (): ReactElement => {
    if (activeCategoryId === 'language' && focus.langPickerOpen) {
      return (
        <Stack direction="column" gap={SPACING.md}>
          <Text role="headlineMd" tone="primary" theme={theme} maxLines={1}>
            {t(locale, 'settings.language')} ({LANGUAGE_CATALOG.length})
          </Text>
          <LanguageSelector
            selectedId={activeLang.id}
            focusedIndex={focus.langPickerIndex}
            maxVisibleOptions={8}
            theme={theme}
          />
        </Stack>
      );
    }

    if (activeCategoryId === 'language') {
      return (
        <Stack direction="column" gap={SPACING.md}>
          <Text role="headlineMd" tone="primary" theme={theme} maxLines={1}>
            {t(locale, 'settings.language')} ({LANGUAGE_CATALOG.length})
          </Text>
          <OptionRow
            label={activeLang.nativeName}
            subtitle={activeLang.englishName}
            icon="language"
            selected
            focused={focus.modalIndex === 0}
            showChevron
            theme={theme}
          />
        </Stack>
      );
    }

    if (activeCategoryId === 'audio') {
      return (
        <Stack direction="column" gap={SPACING.md}>
          <Text role="headlineMd" tone="primary" theme={theme} maxLines={1}>
            {t(locale, 'settings.audioOutput')}
          </Text>
          <Stack direction="column" gap={SPACING.sm}>
            <OptionRow
              label={t(locale, 'settings.audioHdmi')}
              icon="volumeUp"
              selected={system.audioOut === 'hdmi'}
              focused={focus.modalIndex === 1}
              theme={theme}
            />
            <OptionRow
              label={t(locale, 'settings.audioHeadphones')}
              icon="volumeUp"
              selected={system.audioOut === 'headphones'}
              focused={focus.modalIndex === 2}
              theme={theme}
            />
          </Stack>
        </Stack>
      );
    }

    if (activeCategoryId === 'quality') {
      return (
        <Stack direction="column" gap={SPACING.md}>
          <Text role="headlineMd" tone="primary" theme={theme} maxLines={1}>
            {t(locale, 'settings.qualityCap')}
          </Text>
          <Stack direction="column" gap={SPACING.sm}>
            <OptionRow
              label={t(locale, 'settings.quality720')}
              selected={system.qualityCap === '720p'}
              focused={focus.modalIndex === 3}
              theme={theme}
            />
            <OptionRow
              label={t(locale, 'settings.quality1080')}
              selected={system.qualityCap === '1080p'}
              focused={focus.modalIndex === 4}
              theme={theme}
            />
            <OptionRow
              label={t(locale, 'settings.qualityUnlimited')}
              selected={system.qualityCap === 'unlimited'}
              focused={focus.modalIndex === 5}
              theme={theme}
            />
          </Stack>
        </Stack>
      );
    }

    if (activeCategoryId === 'accounts') {
      return (
        <Stack direction="column" gap={SPACING.md}>
          <Text role="headlineMd" tone="primary" theme={theme} maxLines={1}>
            {t(locale, 'home.drawerAccounts')}
          </Text>
          <Stack direction="column" gap={SPACING.sm}>
            <StatusRowCard
              title="SWEET.TV"
              statusLabel={
                system.sweettvSignedIn
                  ? t(locale, 'common.signedIn')
                  : actions.notConnected
              }
              statusTone={system.sweettvSignedIn ? 'success' : 'warning'}
              icon="tv"
              actionLabel={
                system.sweettvSignedIn ? actions.signOut : actions.connect
              }
              actionVariant={system.sweettvSignedIn ? 'destructive' : 'tonal'}
              focused={focus.modalIndex === 6}
              theme={theme}
            />
            <StatusRowCard
              title="YouTube"
              statusLabel={
                system.ytSignedIn
                  ? t(locale, 'common.signedIn')
                  : actions.notConnected
              }
              statusTone={system.ytSignedIn ? 'success' : 'warning'}
              icon="video"
              actionLabel={
                system.ytSignedIn ? actions.signOut : actions.connect
              }
              actionVariant={system.ytSignedIn ? 'destructive' : 'tonal'}
              focused={focus.modalIndex === 7}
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
              focused={focus.modalIndex === 8}
              theme={theme}
            />
          </Stack>
        </Stack>
      );
    }

    if (activeCategoryId === 'power') {
      return (
        <Stack direction="column" gap={SPACING.lg}>
          <Stack direction="column" gap={SPACING.xs}>
            <Text role="headlineMd" tone="primary" theme={theme} maxLines={1}>
              {t(locale, 'cec.title')}
            </Text>
            <Stack direction="row" align="center" gap={SPACING.sm}>
              <StatusDot
                tone={
                  system.cecState === 'on'
                    ? 'success'
                    : system.cecState === 'standby'
                      ? 'warning'
                      : 'muted'
                }
                size={10}
                theme={theme}
              />
              <Text role="bodyMd" tone="secondary" theme={theme} maxLines={1}>
                {cecStatusText}
              </Text>
            </Stack>
          </Stack>

          <Stack direction="row" align="center" gap={SPACING.md}>
            <GlassButton
              label={t(locale, 'cec.wake')}
              variant="primary"
              icon="power"
              height={52}
              focused={focus.modalIndex === 9}
              theme={theme}
            />
            <GlassButton
              label={t(locale, 'cec.standby')}
              variant="secondary"
              icon="power"
              height={52}
              focused={focus.modalIndex === 10}
              theme={theme}
            />
          </Stack>
        </Stack>
      );
    }

    return (
      <Stack direction="column" gap={SPACING.md}>
        <Text role="headlineMd" tone="primary" theme={theme} maxLines={1}>
          {t(locale, 'home.drawerPhoneNetwork')}
        </Text>
        <QrPairingCard
          title={t(locale, 'home.drawerPhoneNetwork')}
          subtitle={`${netName} · ${system.deviceIp}`}
          qrValue={phoneUrl}
          urlLabel={phoneUrl}
          qrSize={180}
          theme={theme}
        />
      </Stack>
    );
  };

  return (
    <TvOsSystemTemplate
      mode="settings"
      title={t(locale, 'settings.title')}
      subtitle={`${netName} · ${system.deviceIp}`}
      categories={categories}
      activeCategoryId={activeCategoryId}
      focusedCategoryIndex={focusedCategoryIndex}
      categoryFocusActive={focusedCategoryIndex >= 0}
      theme={theme}
    >
      {renderDetailPane()}
    </TvOsSystemTemplate>
  );
}
