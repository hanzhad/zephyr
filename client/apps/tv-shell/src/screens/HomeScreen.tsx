import type { ReactElement } from 'react';
import { formatClockTime, t } from '@tvos/protocol';
import {
  TvOsHomeTemplate,
  type AppDockItem,
  type HomeResumePill,
  type ThemeMode,
} from '@tvos/ui-kit';
import type { TvShellStore } from '../hooks/useTvShellStore.js';
import { getLocalizedSectionLabel } from '../utils/channels.js';

export interface HomeScreenProps {
  store: TvShellStore;
  theme?: ThemeMode;
}

export function HomeScreen({ store, theme = 'light' }: HomeScreenProps): ReactElement {
  const { locale, focus, system, quickResume, activeModal, clockNowMs } = store;
  const modalOpen = activeModal !== null;
  const isIdle = focus.idleDimmed && !modalOpen;
  const phoneUrl = `http://${system.deviceIp}:8080`;

  const networkIcon = system.networkKind === 'ethernet' ? 'ethernet' : 'wifi';
  const networkLabel =
    system.networkKind === 'ethernet'
      ? t(locale, 'home.networkEthernet')
      : t(locale, 'home.networkWifi');

  const apps: readonly AppDockItem[] = [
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

  const resumePills: readonly HomeResumePill[] =
    !isIdle && quickResume.length > 0
      ? quickResume.slice(0, 2).map((cap, idx) => {
          const appLabel = cap.appId === 'sweettv' ? 'SWEET.TV' : 'YouTube';
          const sectionLabel = getLocalizedSectionLabel(locale, cap.appId, cap.section);
          return {
            id: `${cap.appId}-${cap.focusKey}-${idx}`,
            label: `${appLabel} · ${sectionLabel}`,
            focused:
              !modalOpen && focus.zone === 'home_resume' && focus.index === idx,
          };
        })
      : [];

  const focusedAppIndex =
    !modalOpen && !isIdle && focus.zone === 'home_apps' ? focus.index : -1;

  return (
    <TvOsHomeTemplate
      clockLabel={formatClockTime(clockNowMs)}
      networkIcon={networkIcon}
      networkLabel={networkLabel}
      apps={apps}
      focusedAppIndex={focusedAppIndex}
      resumePills={resumePills}
      idleDimmed={isIdle}
      pairingCard={{
        title: t(locale, 'home.drawerPhoneNetwork'),
        subtitle: `${networkLabel} · ${system.deviceIp}`,
        qrValue: phoneUrl,
        urlLabel: phoneUrl,
      }}
      theme={theme}
    />
  );
}
