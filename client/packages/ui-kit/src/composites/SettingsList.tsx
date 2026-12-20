import type { ReactElement, ReactNode } from 'react';
import type { ViewStyle } from '@tvos/protocol';
import {
  getThemePalette,
  RADII,
  SPACING,
  type ThemeMode,
} from '../tokens.js';
import { Icon, type IconName } from '../icons/index.js';
import {
  BaseButton,
  Box,
  GlassCard,
  PopoverSurface,
  Stack,
  Text,
} from '../atoms/index.js';
import { OptionRow } from './OptionRow.js';

export interface SettingsCategoryItem {
  id: string;
  label: string;
  icon: IconName;
  valuePreview?: string;
}

export interface SettingsListProps {
  title: string;
  subtitle: string;
  categories: readonly SettingsCategoryItem[];
  activeCategoryId: string;
  focusedCategoryIndex?: number;
  categoryFocusActive?: boolean;
  closeFocused?: boolean;
  width?: number;
  height?: number;
  theme?: ThemeMode;
  style?: ViewStyle;
  children?: ReactNode;
}

/**
 * Zone A1 2-column Spatial Frosted-Glass Settings drill-down container.
 * Uses tonal surface hierarchy with zero 1px dividers and always includes an accessible × close cue.
 */
export function SettingsList({
  title,
  subtitle,
  categories,
  activeCategoryId,
  focusedCategoryIndex = -1,
  categoryFocusActive = true,
  closeFocused = false,
  width = 1280,
  height = 760,
  theme = 'light',
  style,
  children,
}: SettingsListProps): ReactElement {
  const palette = getThemePalette(theme);

  return (
    <PopoverSurface
      theme={theme}
      width={width}
      height={height}
      radius={RADII.xl}
      padding={SPACING.xl}
      style={style}
    >
      <Stack direction="row" align="flex-start" justify="space-between" gap={SPACING.md}>
        <Stack direction="column" gap={SPACING.xs} flexGrow={1} flexShrink={1}>
          <Text role="headlineLg" tone="primary" theme={theme} maxLines={1}>
            {title}
          </Text>
          <Text role="bodyMd" tone="secondary" theme={theme} maxLines={1}>
            {subtitle}
          </Text>
        </Stack>

        <BaseButton
          variant="icon"
          focused={closeFocused}
          theme={theme}
          height={40}
          width={40}
          leading={
            <Icon
              name="close"
              size={18}
              color={closeFocused ? palette.primary : palette.onSurface}
            />
          }
        />
      </Stack>

      <Stack direction="row" gap={SPACING.lg} flexGrow={1} flexShrink={1}>
        <Box width={340}>
          <Stack direction="column" gap={SPACING.xs}>
            {categories.map((cat, idx) => (
              <OptionRow
                key={cat.id}
                label={cat.label}
                value={cat.valuePreview}
                icon={cat.icon}
                selected={cat.id === activeCategoryId}
                focused={categoryFocusActive && idx === focusedCategoryIndex}
                showChevron
                theme={theme}
              />
            ))}
          </Stack>
        </Box>

        <GlassCard
          intensity="tonal"
          theme={theme}
          radius={RADII.xl}
          padding={SPACING.lg}
          style={{ flexGrow: 1, flexShrink: 1 }}
        >
          {children}
        </GlassCard>
      </Stack>
    </PopoverSurface>
  );
}
