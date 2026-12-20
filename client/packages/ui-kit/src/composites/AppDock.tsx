import type { ReactElement } from 'react';
import type { ViewStyle } from '@tvos/protocol';
import { RADII, SPACING, type ThemeMode } from '../tokens.js';
import type { BrandMarkName, IconName } from '../icons/index.js';
import { GlassCard, Stack } from '../atoms/index.js';
import { AppDockTile } from './AppDockTile.js';

export interface AppDockItem {
  id: string;
  label: string;
  subtitle?: string;
  brandMark?: BrandMarkName;
  icon?: IconName;
}

export interface AppDockProps {
  items: readonly AppDockItem[];
  focusedIndex?: number;
  showLabelOnlyOnFocus?: boolean;
  tileWidth?: number;
  tileHeight?: number;
  theme?: ThemeMode;
  style?: ViewStyle;
}

/**
 * Zone A1 floating Spatial Frosted-Glass App Dock for the Zephyr OS Home Launcher.
 */
export function AppDock({
  items,
  focusedIndex = -1,
  showLabelOnlyOnFocus = true,
  tileWidth = 240,
  tileHeight = 176,
  theme = 'light',
  style,
}: AppDockProps): ReactElement {
  return (
    <GlassCard
      intensity="tonal"
      theme={theme}
      radius={RADII.xl}
      padding={SPACING.lg}
      style={style}
    >
      <Stack direction="row" align="flex-start" justify="center" gap={SPACING.lg}>
        {items.map((item, idx) => (
          <AppDockTile
            key={item.id}
            label={item.label}
            subtitle={item.subtitle}
            brandMark={item.brandMark}
            icon={item.icon}
            focused={idx === focusedIndex}
            showLabelOnlyOnFocus={showLabelOnlyOnFocus}
            width={tileWidth}
            height={tileHeight}
            theme={theme}
          />
        ))}
      </Stack>
    </GlassCard>
  );
}
