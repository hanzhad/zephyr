import type { ReactElement } from 'react';
import type { ViewStyle } from '@tvos/protocol';
import {
  getThemePalette,
  RADII,
  SPACING,
  type ThemeMode,
} from '../tokens.js';
import {
  BrandMark,
  Icon,
  type BrandMarkName,
  type IconName,
} from '../icons/index.js';
import {
  BaseButton,
  GlassCard,
  Stack,
  Surface,
  Text,
} from '../atoms/index.js';

export interface AppPillNavItem {
  id: string;
  label: string;
  icon?: IconName;
}

export interface AppPillNavProps {
  appName: string;
  appIcon?: IconName;
  brandMark?: BrandMarkName;
  items: readonly AppPillNavItem[];
  activeId: string;
  focusedIndex?: number;
  showSearchButton?: boolean;
  searchFocused?: boolean;
  theme?: ThemeMode;
  style?: ViewStyle;
}

/**
 * Zone A1 floating top spatial pill navigation bar matching DESIGN.md & TvosUIKit.html.
 * Replaces retired left sidebar rails: installed apps render strictly their own internal sections.
 */
export function AppPillNav({
  appName,
  appIcon = 'movies',
  brandMark,
  items,
  activeId,
  focusedIndex = -1,
  showSearchButton = true,
  searchFocused = false,
  theme = 'light',
  style,
}: AppPillNavProps): ReactElement {
  const palette = getThemePalette(theme);

  return (
    <GlassCard
      intensity="base"
      theme={theme}
      radius={RADII.full}
      padding={SPACING.xs}
      paddingHorizontal={SPACING.sm}
      style={style}
    >
      <Stack direction="row" align="center" gap={SPACING.xs}>
        <Surface
          level="solid"
          theme={theme}
          radius={RADII.full}
          paddingHorizontal={SPACING.md}
          paddingVertical={SPACING.xs}
        >
          <Stack direction="row" align="center" gap={SPACING.sm}>
            {brandMark ? (
              <BrandMark name={brandMark} size={20} />
            ) : (
              <Icon name={appIcon} size={18} color={palette.primary} />
            )}
            <Text role="labelMd" tone="primary" theme={theme} maxLines={1}>
              {appName}
            </Text>
          </Stack>
        </Surface>

        {items.map((item, idx) => {
          const isActive = item.id === activeId;
          const isFocused = idx === focusedIndex;
          return (
            <BaseButton
              key={item.id}
              label={item.label}
              variant={isFocused || isActive ? 'tonal' : 'ghost'}
              focused={isFocused}
              theme={theme}
              height={40}
              paddingHorizontal={SPACING.md}
              leading={
                item.icon ? (
                  <Icon
                    name={item.icon}
                    size={16}
                    color={
                      isFocused || isActive
                        ? palette.primary
                        : palette.onSurfaceVariant
                    }
                  />
                ) : undefined
              }
            />
          );
        })}

        {showSearchButton ? (
          <BaseButton
            variant="icon"
            focused={searchFocused}
            theme={theme}
            height={40}
            width={40}
            leading={
              <Icon
                name="search"
                size={18}
                color={
                  searchFocused ? palette.primary : palette.onSurfaceVariant
                }
              />
            }
          />
        ) : null}
      </Stack>
    </GlassCard>
  );
}
