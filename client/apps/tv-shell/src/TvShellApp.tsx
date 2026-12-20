import type { ReactElement } from 'react';
import type { LocaleCode, TvOsHostBridge } from '@tvos/protocol';
import { Box, COLORS, TV_HEIGHT, TV_WIDTH } from '@tvos/ui-kit';
import { useTvShellStore } from './hooks/useTvShellStore.js';
import { HomeScreen } from './screens/HomeScreen.js';
import { MiniPlayer } from './screens/MiniPlayer.js';
import { OnboardingOverlay } from './screens/OnboardingOverlay.js';
import { PlayerOsd } from './screens/PlayerOsd.js';
import { SweetTvModals } from './screens/SweetTvModals.js';
import { SweetTvScreen } from './screens/SweetTvScreen.js';
import { SystemOverlays } from './screens/SystemOverlays.js';
import { YouTubeScreen } from './screens/YouTubeScreen.js';

export interface TvShellAppProps {
  bridge: TvOsHostBridge;
  initialLocale?: LocaleCode;
}

export function TvShellApp({ bridge, initialLocale }: TvShellAppProps): ReactElement {
  const store = useTvShellStore(bridge, initialLocale);
  const { screen } = store.focus;

  return (
    <Box
      width={TV_WIDTH}
      height={TV_HEIGHT}
      backgroundColor={screen === 'player' ? COLORS.transparent : COLORS.canvas}
      overflow="hidden"
    >
      {screen === 'home' ? <HomeScreen store={store} /> : null}
      {screen === 'sweettv' ? <SweetTvScreen store={store} /> : null}
      {screen === 'youtube' ? <YouTubeScreen store={store} /> : null}
      {screen === 'player' ? <PlayerOsd store={store} /> : null}

      <MiniPlayer store={store} />
      <SweetTvModals store={store} />
      <OnboardingOverlay store={store} />
      <SystemOverlays store={store} />
    </Box>
  );
}
