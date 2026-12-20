import type { ReactElement } from 'react';
import type { ViewStyle } from '@tvos/protocol';
import {
  LANGUAGE_CATALOG,
  SPACING,
  type LanguageOption,
  type ThemeMode,
} from '../tokens.js';
import { Stack } from '../atoms/index.js';
import { OptionRow } from './OptionRow.js';

export interface LanguageSelectorProps {
  selectedId: string;
  focusedIndex: number;
  maxVisibleOptions?: number;
  options?: readonly LanguageOption[];
  theme?: ThemeMode;
  style?: ViewStyle;
}

/**
 * Zone A1 windowed vertical language selector backed by LANGUAGE_CATALOG.
 */
export function LanguageSelector({
  selectedId,
  focusedIndex,
  maxVisibleOptions = 8,
  options = LANGUAGE_CATALOG,
  theme = 'light',
  style,
}: LanguageSelectorProps): ReactElement {
  const safeFocus = Math.max(0, Math.min(options.length - 1, focusedIndex));
  const half = Math.floor(maxVisibleOptions / 2);
  let start = Math.max(0, safeFocus - half);
  if (start + maxVisibleOptions > options.length) {
    start = Math.max(0, options.length - maxVisibleOptions);
  }
  const slice = options.slice(start, start + maxVisibleOptions);

  return (
    <Stack direction="column" gap={SPACING.xs} style={style}>
      {slice.map((opt, idx) => {
        const globalIdx = start + idx;
        return (
          <OptionRow
            key={opt.id}
            label={opt.nativeName}
            value={opt.englishName}
            selected={opt.id === selectedId}
            focused={globalIdx === safeFocus}
            theme={theme}
          />
        );
      })}
    </Stack>
  );
}
