import type { ReactElement } from 'react';
import type { ViewStyle } from '@tvos/protocol';
import {
  getThemePalette,
  RADII,
  SPACING,
  type ThemeMode,
} from '../tokens.js';
import { Icon, type IconName } from '../icons/index.js';
import { BaseButton, Stack } from '../atoms/index.js';

export interface FilterPillItem {
  id: string;
  label: string;
  icon?: IconName;
}

export interface FilterPillsProps {
  items: readonly FilterPillItem[];
  activeId: string;
  pendingId?: string | null;
  focusedIndex?: number;
  compact?: boolean;
  theme?: ThemeMode;
  style?: ViewStyle;
}

/**
 * Zone A1 single-row horizontal translucent filter pill strip.
 * Zero wrapping, zero desktop scroll arrows.
 */
export function FilterPills({
  items,
  activeId,
  pendingId = null,
  focusedIndex = -1,
  compact = false,
  theme = 'light',
  style,
}: FilterPillsProps): ReactElement {
  const palette = getThemePalette(theme);
  const height = compact ? 34 : 40;
  const paddingHorizontal = compact ? SPACING.md : SPACING.lg;

  return (
    <Stack direction="row" align="center" gap={SPACING.sm} style={style}>
      {items.map((item, idx) => {
        const isActive = item.id === activeId;
        const isPending = pendingId !== null && item.id === pendingId;
        const isFocused = idx === focusedIndex;

        return (
          <BaseButton
            key={item.id}
            label={item.label}
            variant={isActive || isFocused || isPending ? 'tonal' : 'secondary'}
            focused={isFocused}
            theme={theme}
            height={height}
            paddingHorizontal={paddingHorizontal}
            radius={RADII.full}
            leading={
              item.icon ? (
                <Icon
                  name={item.icon}
                  size={15}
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
    </Stack>
  );
}
