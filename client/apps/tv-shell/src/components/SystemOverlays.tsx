import type { ReactElement } from 'react';
import { Text, View } from '@tvos/reconciler';
import { t, type LocaleCode } from '@tvos/protocol';
import {
  Button,
  Icon,
  ModalFrame,
  QrCode,
  Snackbar,
  TextInput,
} from '@tvos/ui-kit';
import type { TvShellStore } from '../hooks/useTvShellStore.js';
import {
  COLORS,
  RADII,
  SAFE_MARGIN_V,
  TV_HEIGHT,
  TV_WIDTH,
  TYPOGRAPHY,
} from '../theme.js';
import { FocusFrame } from './FocusFrame.js';
import { SettingsScreen } from './SettingsScreen.js';

export interface SystemOverlaysProps {
  store: TvShellStore;
}

const SEARCH_PRESETS = ['', 'Дюна', 'Кайдаша', 'Холостяк', 'Карпати', 'МастерШеф'] as const;

function getAccountVerbLabels(locale: LocaleCode): {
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

function ModalAccountRow({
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

export function SystemOverlays({ store }: SystemOverlaysProps): ReactElement | null {
  const { activeModal, cast, locale, focus, system, toast, timeline, searchDraft } = store;

  if (!activeModal && cast.owner === 'shell' && !toast) {
    return null;
  }

  const phoneUrl = `http://${system.deviceIp}:8080`;
  const accountVerbs = getAccountVerbLabels(locale);

  return (
    <View
      style={{
        position: 'absolute',
        top: 0,
        left: 0,
        width: TV_WIDTH,
        height: TV_HEIGHT,
      }}
    >
      {/* Settings Modal (Option C 2-col SettingsSplitList) */}
      {activeModal === 'settings' ? <SettingsScreen store={store} /> : null}

      {/* Power / HDMI-CEC Modal */}
      {activeModal === 'cec' ? (
        <ModalFrame
          title={t(locale, 'cec.title')}
          subtitle={
            system.cecState === 'on'
              ? t(locale, 'cec.stateOn')
              : system.cecState === 'standby'
                ? t(locale, 'cec.stateStandby')
                : t(locale, 'cec.stateUnknown')
          }
          width={860}
        >
          <View style={{ gap: 14 }}>
            <Button
              label={t(locale, 'cec.standby')}
              variant={system.cecState === 'standby' ? 'primary' : 'secondary'}
              accentColor={COLORS.accentIce}
              icon="power"
              focused={focus.modalIndex === 0}
            />
            <Button
              label={t(locale, 'cec.wake')}
              variant={system.cecState === 'on' ? 'primary' : 'secondary'}
              accentColor={COLORS.accentIce}
              icon="power"
              focused={focus.modalIndex === 1}
            />
            <Button
              label={t(locale, 'cec.restart')}
              variant="secondary"
              icon="replay"
              focused={focus.modalIndex === 2}
            />
            <Button
              label={t(locale, 'common.close')}
              variant="ghost"
              icon="close"
              focused={focus.modalIndex === 3}
            />
          </View>
        </ModalFrame>
      ) : null}

      {/* Accounts Modal — zero tautology, action-verb buttons only */}
      {activeModal === 'accounts' ? (
        <ModalFrame title={t(locale, 'home.drawerAccounts')} width={960}>
          <View style={{ gap: 14 }}>
            <ModalAccountRow
              title="SWEET.TV"
              statusText={
                system.sweettvSignedIn
                  ? t(locale, 'common.signedIn')
                  : accountVerbs.notConnected
              }
              connected={system.sweettvSignedIn}
              actionLabel={
                system.sweettvSignedIn ? accountVerbs.signOut : accountVerbs.connect
              }
              actionVariant={system.sweettvSignedIn ? 'destructive' : 'primary'}
              focused={focus.modalIndex === 0}
            />
            <ModalAccountRow
              title="YouTube"
              statusText={
                system.ytSignedIn
                  ? t(locale, 'common.signedIn')
                  : accountVerbs.notConnected
              }
              connected={system.ytSignedIn}
              actionLabel={
                system.ytSignedIn ? accountVerbs.signOut : accountVerbs.connect
              }
              actionVariant={system.ytSignedIn ? 'destructive' : 'primary'}
              focused={focus.modalIndex === 1}
            />
            <ModalAccountRow
              title={t(locale, 'onboarding.ytKeysWizard')}
              statusText={
                system.ytKeysConfigured
                  ? t(locale, 'onboarding.statusDone')
                  : t(locale, 'onboarding.statusTodo')
              }
              connected={system.ytKeysConfigured}
              actionLabel={t(locale, 'common.open')}
              actionVariant="secondary"
              focused={focus.modalIndex === 2}
            />
            <Button
              label={t(locale, 'common.close')}
              variant="ghost"
              icon="close"
              focused={focus.modalIndex === 3}
            />
          </View>
        </ModalFrame>
      ) : null}

      {/* Phone & Network Modal — real scannable QrCode + clean LAN URL */}
      {activeModal === 'phone_network' ? (
        <ModalFrame title={t(locale, 'home.drawerPhoneNetwork')} width={920}>
          <View style={{ flexDirection: 'row', gap: 32, alignItems: 'center' }}>
            <QrCode value={phoneUrl} size={210} />
            <View style={{ gap: 16, flexGrow: 1, alignItems: 'flex-start' }}>
              <Text maxLines={1} style={{ ...TYPOGRAPHY.cardTitle, fontSize: 28 }}>
                {phoneUrl}
              </Text>
              <View style={{ flexDirection: 'row', alignItems: 'center', gap: 10 }}>
                <Icon
                  name={system.networkKind === 'ethernet' ? 'ethernet' : 'wifi'}
                  size={22}
                  color={COLORS.accentIce}
                />
                <Text maxLines={1} style={TYPOGRAPHY.meta}>
                  {system.networkKind === 'ethernet'
                    ? t(locale, 'home.networkEthernet')
                    : t(locale, 'home.networkWifi')}{' '}
                  · {system.deviceIp}
                </Text>
              </View>
              <Button
                label={t(locale, 'common.close')}
                variant="secondary"
                icon="close"
                focused={true}
              />
            </View>
          </View>
        </ModalFrame>
      ) : null}

      {/* Search Modal */}
      {activeModal === 'search_input' ? (
        <ModalFrame title={t(locale, 'common.search')} width={920}>
          <View style={{ gap: 12 }}>
            <TextInput
              value={searchDraft}
              placeholder={t(locale, 'sweettv.searchPrompt')}
              leadingIcon="search"
              focused={false}
              width={856}
            />
            {SEARCH_PRESETS.map((preset, idx) => (
              <OptionPill
                key={preset || '__clear__'}
                label={preset || t(locale, 'common.clear')}
                selected={false}
                focused={focus.modalIndex === idx}
              />
            ))}
            <Button
              label={t(locale, 'common.close')}
              variant="ghost"
              icon="close"
              focused={focus.modalIndex === SEARCH_PRESETS.length}
            />
          </View>
        </ModalFrame>
      ) : null}

      {/* Player Info Modal */}
      {activeModal === 'player_info' ? (
        <ModalFrame
          title={timeline.effectiveSnapshot.title ?? t(locale, 'common.info')}
          subtitle={
            timeline.resolved.currentProgram?.subtitle ??
            `${timeline.effectiveSnapshot.mode.toUpperCase()} · ${timeline.effectiveSnapshot.abrCap ?? '1080p'}`
          }
          width={920}
        >
          <View style={{ gap: 16, alignItems: 'flex-start' }}>
            {timeline.resolved.currentProgram?.title ? (
              <Text maxLines={2} style={TYPOGRAPHY.body}>
                {timeline.resolved.currentProgram.title}
              </Text>
            ) : null}
            <Button
              label={t(locale, 'common.close')}
              variant="secondary"
              icon="close"
              focused={true}
            />
          </View>
        </ModalFrame>
      ) : null}

      {/* Cast / Standby Overlay */}
      {cast.owner !== 'shell' ? (
        <ModalFrame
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
          titleColor={COLORS.accentIce}
          width={960}
          padding={44}
        >
          <View style={{ gap: 20, alignItems: 'center' }}>
            <Icon name="cast" size={44} color={COLORS.accentIce} />

            {cast.deviceName ? (
              <Text maxLines={1} style={TYPOGRAPHY.sectionTitle}>
                {cast.deviceName}
              </Text>
            ) : null}

            {cast.pinCode ? (
              <View
                style={{
                  backgroundColor: COLORS.elevatedBright,
                  borderRadius: RADII.xl,
                  paddingHorizontal: 32,
                  paddingVertical: 14,
                }}
              >
                <Text maxLines={1} style={{ ...TYPOGRAPHY.heroTitle, color: COLORS.gold }}>
                  {t(locale, 'cast.airplayPin', { pin: cast.pinCode })}
                </Text>
              </View>
            ) : null}

            {cast.owner === 'miracast' ? (
              <Text maxLines={1} style={TYPOGRAPHY.body}>
                {t(locale, 'cast.miracastHint')}
              </Text>
            ) : null}

            <Button
              label={t(locale, 'cast.returnToShell')}
              variant="primary"
              accentColor={COLORS.accentIce}
              icon="back"
              size="lg"
              focused={true}
            />
          </View>
        </ModalFrame>
      ) : null}

      {/* Bottom-aligned floating Snackbar notification */}
      {toast ? (
        <View
          style={{
            position: 'absolute',
            bottom: SAFE_MARGIN_V,
            left: 0,
            right: 0,
            alignItems: 'center',
          }}
        >
          <Snackbar
            message={toast.message}
            tone={toast.tone === 'error' ? 'error' : 'info'}
          />
        </View>
      ) : null}
    </View>
  );
}

function OptionPill({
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
          height: 54,
          paddingHorizontal: 24,
          borderRadius: RADII.lg,
          backgroundColor: selected
            ? COLORS.accentIce
            : focused
              ? COLORS.surfaceHover
              : COLORS.elevated,
          justifyContent: 'center',
        }}
      >
        <Text
          maxLines={1}
          style={{
            ...TYPOGRAPHY.chip,
            fontSize: 22,
            color: selected ? COLORS.textDark : COLORS.textPrimary,
          }}
        >
          {label}
        </Text>
      </View>
    </FocusFrame>
  );
}
