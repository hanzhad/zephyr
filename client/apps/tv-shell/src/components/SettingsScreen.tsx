import type { ReactElement } from 'react';
import { Text, View } from '@tvos/reconciler';
import { t, type LocaleCode } from '@tvos/protocol';
import {
  Button,
  FocusFrame,
  Icon,
  QrCode,
  SettingsSplitList,
  type SettingsCategoryItem,
} from '@tvos/ui-kit';
import {
  COLORS,
  LANGUAGE_CATALOG,
  RADII,
  TV_HEIGHT,
  TV_WIDTH,
  TYPOGRAPHY,
  resolveLanguageOption,
} from '@tvos/ui-kit/tokens';
import type { TvShellStore } from '../hooks/useTvShellStore.js';

export interface SettingsScreenProps {
  store: TvShellStore;
}

type SettingsCategoryId =
  | 'language'
  | 'audio'
  | 'quality'
  | 'accounts'
  | 'power'
  | 'network';

function getActionLabels(locale: LocaleCode): {
  signOut: string;
  connect: string;
  notConnected: string;
} {
  if (locale === 'ru') {
    return {
      signOut: 'Выйти',
      connect: 'Подключить',
      notConnected: 'Не подключено',
    };
  }
  if (locale === 'uk') {
    return {
      signOut: 'Вийти',
      connect: 'Підключити',
      notConnected: 'Не підключено',
    };
  }
  return {
    signOut: 'Sign out',
    connect: 'Connect',
    notConnected: 'Not connected',
  };
}

function SelectableOptionRow({
  label,
  selected,
  focused,
}: {
  label: string;
  selected: boolean;
  focused: boolean;
}): ReactElement {
  return (
    <FocusFrame focused={focused} borderRadius={RADII.lg}>
      <View
        style={{
          height: 58,
          paddingHorizontal: 20,
          borderRadius: RADII.lg,
          backgroundColor: selected
            ? COLORS.accentIceSoft
            : focused
              ? COLORS.surfaceHover
              : COLORS.elevated,
          flexDirection: 'row',
          alignItems: 'center',
          justifyContent: 'space-between',
          gap: 14,
        }}
      >
        <Text
          maxLines={1}
          style={{
            ...TYPOGRAPHY.cardTitle,
            fontSize: 22,
            color: selected ? COLORS.accentIce : COLORS.textPrimary,
          }}
        >
          {label}
        </Text>
        {selected ? <Icon name="check" size={22} color={COLORS.accentIce} /> : null}
      </View>
    </FocusFrame>
  );
}

function AccountActionRow({
  title,
  statusText,
  connected,
  actionLabel,
  actionVariant,
  focused,
}: {
  title: string;
  statusText: string;
  connected: boolean;
  actionLabel: string;
  actionVariant: 'primary' | 'secondary' | 'destructive';
  focused: boolean;
}): ReactElement {
  return (
    <View
      style={{
        height: 76,
        paddingHorizontal: 20,
        borderRadius: RADII.lg,
        backgroundColor: focused ? COLORS.surfaceHover : COLORS.elevated,
        flexDirection: 'row',
        alignItems: 'center',
        justifyContent: 'space-between',
        gap: 16,
      }}
    >
      <View style={{ gap: 4, flexGrow: 1 }}>
        <Text maxLines={1} style={{ ...TYPOGRAPHY.cardTitle, fontSize: 22 }}>
          {title}
        </Text>
        <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8 }}>
          <View
            style={{
              width: 10,
              height: 10,
              borderRadius: 5,
              backgroundColor: connected ? COLORS.green : COLORS.amber,
            }}
          />
          <Text maxLines={1} style={{ ...TYPOGRAPHY.meta, fontSize: 18 }}>
            {statusText}
          </Text>
        </View>
      </View>

      <Button
        label={actionLabel}
        variant={actionVariant}
        accentColor={COLORS.accentIce}
        size="sm"
        focused={focused}
      />
    </View>
  );
}

export function SettingsScreen({ store }: SettingsScreenProps): ReactElement {
  const { locale, selectedLanguageId, focus, system } = store;

  const activeLang = resolveLanguageOption(selectedLanguageId);
  const actions = getActionLabels(locale);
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
      iconName: 'language',
      valueSummary: activeLang.nativeName,
    },
    {
      id: 'audio',
      label: t(locale, 'settings.audioOutput'),
      iconName: 'volumeUp',
      valueSummary:
        system.audioOut === 'hdmi'
          ? t(locale, 'settings.audioHdmi')
          : t(locale, 'settings.audioHeadphones'),
    },
    {
      id: 'quality',
      label: t(locale, 'settings.qualityCap'),
      iconName: 'tv',
      valueSummary:
        system.qualityCap === '720p'
          ? t(locale, 'settings.quality720')
          : system.qualityCap === '1080p'
            ? t(locale, 'settings.quality1080')
            : t(locale, 'settings.qualityUnlimited'),
    },
    {
      id: 'accounts',
      label: t(locale, 'home.drawerAccounts'),
      iconName: 'accounts',
      valueSummary: `${signedInCount}/2`,
    },
    {
      id: 'power',
      label: t(locale, 'cec.title'),
      iconName: 'power',
      valueSummary: cecStatusText,
    },
    {
      id: 'network',
      label: t(locale, 'home.drawerPhoneNetwork'),
      iconName: system.networkKind === 'ethernet' ? 'ethernet' : 'wifi',
      valueSummary: system.deviceIp,
    },
  ];

  const langOptions = LANGUAGE_CATALOG.map((opt) => ({
    id: opt.id,
    label: opt.nativeName,
    subtitle: opt.englishName,
    selected: opt.id === activeLang.id,
  }));

  const focusedCategoryIndex =
    !focus.langPickerOpen && focus.modalIndex === 0
      ? 0
      : !focus.langPickerOpen && activeCategoryId === 'network'
        ? 5
        : null;

  const renderCategoryDetail = (): ReactElement => {
    if (activeCategoryId === 'language') {
      return (
        <View style={{ gap: 18 }}>
          <Text maxLines={1} style={TYPOGRAPHY.sectionTitle}>
            {t(locale, 'settings.language')} ({LANGUAGE_CATALOG.length})
          </Text>
          <SelectableOptionRow
            label={activeLang.nativeName}
            selected={true}
            focused={focus.modalIndex === 0}
          />
          <Text maxLines={1} style={TYPOGRAPHY.meta}>
            {activeLang.englishName}
          </Text>
        </View>
      );
    }

    if (activeCategoryId === 'audio') {
      return (
        <View style={{ gap: 16 }}>
          <Text maxLines={1} style={TYPOGRAPHY.sectionTitle}>
            {t(locale, 'settings.audioOutput')}
          </Text>
          <View style={{ gap: 12 }}>
            <SelectableOptionRow
              label={t(locale, 'settings.audioHdmi')}
              selected={system.audioOut === 'hdmi'}
              focused={focus.modalIndex === 1}
            />
            <SelectableOptionRow
              label={t(locale, 'settings.audioHeadphones')}
              selected={system.audioOut === 'headphones'}
              focused={focus.modalIndex === 2}
            />
          </View>
        </View>
      );
    }

    if (activeCategoryId === 'quality') {
      return (
        <View style={{ gap: 16 }}>
          <Text maxLines={1} style={TYPOGRAPHY.sectionTitle}>
            {t(locale, 'settings.qualityCap')}
          </Text>
          <View style={{ gap: 12 }}>
            <SelectableOptionRow
              label={t(locale, 'settings.quality720')}
              selected={system.qualityCap === '720p'}
              focused={focus.modalIndex === 3}
            />
            <SelectableOptionRow
              label={t(locale, 'settings.quality1080')}
              selected={system.qualityCap === '1080p'}
              focused={focus.modalIndex === 4}
            />
            <SelectableOptionRow
              label={t(locale, 'settings.qualityUnlimited')}
              selected={system.qualityCap === 'unlimited'}
              focused={focus.modalIndex === 5}
            />
          </View>
        </View>
      );
    }

    if (activeCategoryId === 'accounts') {
      return (
        <View style={{ gap: 16 }}>
          <Text maxLines={1} style={TYPOGRAPHY.sectionTitle}>
            {t(locale, 'home.drawerAccounts')}
          </Text>
          <View style={{ gap: 12 }}>
            <AccountActionRow
              title="SWEET.TV"
              statusText={
                system.sweettvSignedIn
                  ? t(locale, 'common.signedIn')
                  : actions.notConnected
              }
              connected={system.sweettvSignedIn}
              actionLabel={
                system.sweettvSignedIn ? actions.signOut : actions.connect
              }
              actionVariant={system.sweettvSignedIn ? 'destructive' : 'primary'}
              focused={focus.modalIndex === 6}
            />
            <AccountActionRow
              title="YouTube"
              statusText={
                system.ytSignedIn
                  ? t(locale, 'common.signedIn')
                  : actions.notConnected
              }
              connected={system.ytSignedIn}
              actionLabel={
                system.ytSignedIn ? actions.signOut : actions.connect
              }
              actionVariant={system.ytSignedIn ? 'destructive' : 'primary'}
              focused={focus.modalIndex === 7}
            />
            <AccountActionRow
              title={t(locale, 'onboarding.ytKeysWizard')}
              statusText={
                system.ytKeysConfigured
                  ? t(locale, 'onboarding.statusDone')
                  : t(locale, 'onboarding.statusTodo')
              }
              connected={system.ytKeysConfigured}
              actionLabel={t(locale, 'common.open')}
              actionVariant="secondary"
              focused={focus.modalIndex === 8}
            />
          </View>
        </View>
      );
    }

    if (activeCategoryId === 'power') {
      return (
        <View style={{ gap: 18 }}>
          <View style={{ gap: 6 }}>
            <Text maxLines={1} style={TYPOGRAPHY.sectionTitle}>
              {t(locale, 'cec.title')}
            </Text>
            <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8 }}>
              <View
                style={{
                  width: 10,
                  height: 10,
                  borderRadius: 5,
                  backgroundColor:
                    system.cecState === 'on'
                      ? COLORS.green
                      : system.cecState === 'standby'
                        ? COLORS.amber
                        : COLORS.textMuted,
                }}
              />
              <Text maxLines={1} style={TYPOGRAPHY.meta}>
                {cecStatusText}
              </Text>
            </View>
          </View>

          <View style={{ flexDirection: 'row', gap: 16 }}>
            <Button
              label={t(locale, 'cec.wake')}
              variant="primary"
              accentColor={COLORS.accentIce}
              icon="power"
              size="lg"
              focused={focus.modalIndex === 9}
            />
            <Button
              label={t(locale, 'cec.standby')}
              variant="secondary"
              icon="power"
              size="lg"
              focused={focus.modalIndex === 10}
            />
          </View>
        </View>
      );
    }

    // Phone & Network category: real scannable QrCode + clean LAN URL
    return (
      <View style={{ gap: 20 }}>
        <Text maxLines={1} style={TYPOGRAPHY.sectionTitle}>
          {t(locale, 'home.drawerPhoneNetwork')}
        </Text>
        <View style={{ flexDirection: 'row', alignItems: 'center', gap: 28 }}>
          <QrCode value={phoneUrl} size={200} />
          <View style={{ gap: 12, flexGrow: 1 }}>
            <Text maxLines={1} style={{ ...TYPOGRAPHY.cardTitle, fontSize: 26 }}>
              {phoneUrl}
            </Text>
            <View style={{ flexDirection: 'row', alignItems: 'center', gap: 10 }}>
              <Icon
                name={system.networkKind === 'ethernet' ? 'ethernet' : 'wifi'}
                size={22}
                color={COLORS.accentIce}
              />
              <Text maxLines={1} style={TYPOGRAPHY.meta}>
                {netName} · {system.deviceIp}
              </Text>
            </View>
          </View>
        </View>
      </View>
    );
  };

  return (
    <View
      style={{
        position: 'absolute',
        top: 0,
        left: 0,
        width: TV_WIDTH,
        height: TV_HEIGHT,
        backgroundColor: COLORS.modalBackdrop,
        justifyContent: 'center',
        alignItems: 'center',
      }}
    >
      <SettingsSplitList
        title={t(locale, 'settings.title')}
        subtitle={`${netName} · ${system.deviceIp}`}
        categories={categories}
        activeCategoryId={activeCategoryId}
        focusedCategoryIndex={focusedCategoryIndex}
        detailTitle={
          activeCategoryId === 'language' && focus.langPickerOpen
            ? `${t(locale, 'settings.language')} (${LANGUAGE_CATALOG.length})`
            : undefined
        }
        options={
          activeCategoryId === 'language' && focus.langPickerOpen
            ? langOptions
            : undefined
        }
        focusedOptionIndex={
          activeCategoryId === 'language' && focus.langPickerOpen
            ? focus.langPickerIndex
            : null
        }
        maxVisibleOptions={8}
        width={1380}
        height={780}
        accentColor={COLORS.accentIce}
        accentSoftColor={COLORS.accentIceSoft}
        renderDetail={
          activeCategoryId === 'language' && focus.langPickerOpen
            ? undefined
            : renderCategoryDetail
        }
      />
    </View>
  );
}
