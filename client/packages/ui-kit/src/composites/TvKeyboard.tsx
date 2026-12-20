import type { ReactElement } from 'react';
import type { ViewStyle } from '@tvos/protocol';
import {
  getThemePalette,
  RADII,
  SPACING,
  type ThemeMode,
} from '../tokens.js';
import { Icon } from '../icons/index.js';
import {
  BaseButton,
  BaseInput,
  GlassCard,
  Stack,
  Text,
} from '../atoms/index.js';

export type KeyboardLayoutId = 'qwerty' | 'cyrillic' | 'numeric';

export const KEYBOARD_ROWS: Record<KeyboardLayoutId, readonly (readonly string[])[]> = {
  qwerty: [
    ['Q', 'W', 'E', 'R', 'T', 'Y', 'U', 'I', 'O', 'P'],
    ['A', 'S', 'D', 'F', 'G', 'H', 'J', 'K', 'L', 'DEL'],
    ['Z', 'X', 'C', 'V', 'B', 'N', 'M', 'SPACE', 'GO'],
  ],
  cyrillic: [
    ['Й', 'Ц', 'У', 'К', 'Е', 'Н', 'Г', 'Ш', 'Щ', 'З'],
    ['Ф', 'Ы', 'В', 'А', 'П', 'Р', 'О', 'Л', 'Д', 'DEL'],
    ['Я', 'Ч', 'С', 'М', 'И', 'Т', 'Ь', 'SPACE', 'GO'],
  ],
  numeric: [
    ['1', '2', '3'],
    ['4', '5', '6'],
    ['7', '8', '9'],
    ['DEL', '0', 'GO'],
  ],
};

export interface TvKeyboardProps {
  value: string;
  placeholder?: string;
  layout?: KeyboardLayoutId;
  focusedRow?: number;
  focusedCol?: number;
  inputFocused?: boolean;
  presets?: readonly string[];
  focusedPresetIndex?: number;
  submitLabel?: string;
  spaceLabel?: string;
  theme?: ThemeMode;
  style?: ViewStyle;
}

/**
 * Zone A1 D-Pad navigable Spatial Frosted-Glass on-screen keyboard.
 * Composes Zone A0 BaseInput + BaseButton + GlassCard.
 */
export function TvKeyboard({
  value,
  placeholder = 'Search',
  layout = 'qwerty',
  focusedRow = -1,
  focusedCol = -1,
  inputFocused = false,
  presets,
  focusedPresetIndex = -1,
  submitLabel = 'Search',
  spaceLabel = 'Space',
  theme = 'light',
  style,
}: TvKeyboardProps): ReactElement {
  const palette = getThemePalette(theme);
  const rows = KEYBOARD_ROWS[layout];

  return (
    <GlassCard
      intensity="base"
      theme={theme}
      radius={RADII.xl}
      padding={SPACING.lg}
      style={style}
    >
      <Stack direction="column" gap={SPACING.md}>
        <BaseInput
          value={value}
          placeholder={placeholder}
          focused={inputFocused}
          theme={theme}
          leading={<Icon name="search" size={18} color={palette.onSurfaceVariant} />}
        />

        {presets && presets.length > 0 ? (
          <Stack direction="row" align="center" gap={SPACING.sm}>
            {presets.map((preset, idx) => (
              <BaseButton
                key={preset}
                label={preset}
                variant={idx === focusedPresetIndex ? 'tonal' : 'secondary'}
                focused={idx === focusedPresetIndex}
                theme={theme}
                height={36}
                paddingHorizontal={SPACING.md}
              />
            ))}
          </Stack>
        ) : null}

        <Stack direction="column" gap={SPACING.sm}>
          {rows.map((row, rIdx) => (
            <Stack
              key={`kb-row-${rIdx}`}
              direction="row"
              align="center"
              justify="center"
              gap={SPACING.xs}
            >
              {row.map((key, cIdx) => {
                const isFocused = rIdx === focusedRow && cIdx === focusedCol;
                const isSubmit = key === 'GO';
                const isDel = key === 'DEL';
                const isSpace = key === 'SPACE';

                return (
                  <BaseButton
                    key={`${rIdx}-${key}`}
                    label={
                      isDel
                        ? undefined
                        : isSubmit
                          ? submitLabel
                          : isSpace
                            ? spaceLabel
                            : key
                    }
                    variant={isSubmit ? 'primary' : 'tonal'}
                    focused={isFocused}
                    theme={theme}
                    height={46}
                    width={isSpace ? 136 : isSubmit ? 112 : 58}
                    paddingHorizontal={SPACING.sm}
                    radius={RADII.md}
                    leading={
                      isDel ? (
                        <Icon
                          name="backspace"
                          size={18}
                          color={isFocused ? palette.primary : palette.onSurface}
                        />
                      ) : undefined
                    }
                  />
                );
              })}
            </Stack>
          ))}
        </Stack>

        <Text role="labelSm" tone="secondary" theme={theme} align="center" maxLines={1}>
          {layout.toUpperCase()}
        </Text>
      </Stack>
    </GlassCard>
  );
}
