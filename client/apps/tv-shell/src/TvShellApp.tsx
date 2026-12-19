import type { ReactElement } from 'react';
import { View } from '@tvos/reconciler';
import type { LocaleCode, TvOsHostBridge } from '@tvos/protocol';
import { HomeScreen } from './components/HomeScreen.js';
import { MiniPlayer } from './components/MiniPlayer.js';
import { OnboardingOverlay } from './components/OnboardingOverlay.js';
import { PlayerOsd } from './components/PlayerOsd.js';
import { SweetTvModals } from './components/SweetTvModals.js';
import { SweetTvScreen } from './components/SweetTvScreen.js';
import { SystemOverlays } from './components/SystemOverlays.js';
import { YouTubeScreen } from './components/YouTubeScreen.js';
import { useTvShellStore } from './hooks/useTvShellStore.js';
import { COLORS, TV_HEIGHT, TV_WIDTH } from './theme.js';

export interface TvShellAppProps {
  bridge: TvOsHostBridge;
  initialLocale?: LocaleCode;
}

export function TvShellApp({ bridge, initialLocale }: TvShellAppProps): ReactElement {
  const store = useTvShellStore(bridge, initialLocale);
  const { screen } = store.focus;

  return (
    <View
      style={{
        width: TV_WIDTH,
        height: TV_HEIGHT,
        backgroundColor:
          screen === 'player' ? COLORS.transparent : COLORS.bg,
        overflow: 'hidden',
      }}
    >
      {screen === 'home' ? <HomeScreen store={store} /> : null}
      {screen === 'sweettv' ? <SweetTvScreen store={store} /> : null}
      {screen === 'youtube' ? <YouTubeScreen store={store} /> : null}
      {screen === 'player' ? <PlayerOsd store={store} /> : null}

      <MiniPlayer store={store} />
      <SweetTvModals store={store} />
      <OnboardingOverlay store={store} />
      <SystemOverlays store={store} />
    </View>
  );
}
