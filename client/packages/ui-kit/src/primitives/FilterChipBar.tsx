import type { ReactElement } from 'react';
import { Text, View } from '@tvos/reconciler';
import type { ViewStyle } from '@tvos/protocol';
import { Icon, type IconName } from '../icons/index.js';
import { COLORS, RADII, TYPOGRAPHY } from '../tokens.js';
import { FocusFrame } from './FocusFrame.js';

export interface FilterChipItem {
  id: string;
  label: string;
  icon?: IconName;
}

export interface FilterChipBarProps {
  chips: readonly FilterChipItem[];
  activeId: string;
  focusedIndex?: number | null;
  maxVisible?: number;
  accentColor?: number;
  activeTextColor?: number;
  height?: number;
  gap?: number;
  style?: ViewStyle;
}

/**
 * Strictly single-row pill filter bar.
 * Active pill uses crisp white (#FFFFFF) or ice-blue (#A8C7FA) fill with #0B0D11 text.
 */
export function FilterChipBar({
  chips,
  activeId,
  focusedIndex = null,
  maxVisible = 9,
  accentColor = COLORS.white,
  activeTextColor = COLORS.textDark,
  height = 50,
  gap = 10,
  style,
}: FilterChipBarProps): ReactElement | null {
  const visible = chips.slice(0, Math.max(0, maxVisible));
  if (visible.length === 0) {
    return null;
  }

  const innerHeight = Math.max(36, height - 8);

  return (
    <View
      style={{
        flexDirection: 'row',
        alignItems: 'center',
        height,
        gap,
        overflow: 'hidden',
        ...style,
      }}
    >
      {visible.map((chip, idx) => {
        const focused = focusedIndex === idx;
        const active = chip.id === activeId;
        const fg = active ? activeTextColor : COLORS.textPrimary;
        return (
          <FocusFrame key={chip.id} focused={focused} borderRadius={RADII.pill} padding={3}>
            <View
              style={{
                height: innerHeight,
                paddingHorizontal: 18,
                borderRadius: RADII.pill,
                backgroundColor: active
                  ? accentColor
                  : focused
                    ? COLORS.elevatedBright
                    : COLORS.surface,
                flexDirection: 'row',
                alignItems: 'center',
                gap: 8,
              }}
            >
              {chip.icon ? <Icon name={chip.icon} size={18} color={fg} /> : null}
              <Text
                maxLines={1}
                style={{
                  ...TYPOGRAPHY.chip,
                  fontSize: 20,
                  color: fg,
                }}
              >
                {chip.label}
              </Text>
            </View>
          </FocusFrame>
        );
      })}
    </View>
  );
}
