import type { ReactElement } from 'react';
import { Text, View } from '@tvos/reconciler';
import type { ViewStyle } from '@tvos/protocol';
import { Icon } from '../icons/index.js';
import {
  COLORS,
  LANGUAGE_CATALOG,
  RADII,
  TYPOGRAPHY,
  type LanguageOption,
} from '../tokens.js';
import { FocusFrame } from './FocusFrame.js';

export const LANGUAGE_PICKER_COLUMNS = 2;
export const LANGUAGE_PICKER_ROWS = 6;
export const LANGUAGE_PICKER_PAGE_SIZE = LANGUAGE_PICKER_COLUMNS * LANGUAGE_PICKER_ROWS; // 12
export const LANGUAGE_PICKER_CELL_WIDTH = 510;
export const LANGUAGE_PICKER_CELL_HEIGHT = 68;
export const LANGUAGE_PICKER_CELL_GAP = 12;

export interface LanguagePickerWindow {
  page: number;
  totalPages: number;
  start: number;
  end: number;
  hasPrev: boolean;
  hasNext: boolean;
}

export function computeLanguagePickerWindow(
  total: number,
  focusedIndex: number,
  columns = LANGUAGE_PICKER_COLUMNS,
  rows = LANGUAGE_PICKER_ROWS
): LanguagePickerWindow {
  const pageSize = Math.max(1, columns * rows);
  const safeTotal = Math.max(0, total);
  const totalPages = Math.max(1, Math.ceil(safeTotal / pageSize));
  const clamped = safeTotal > 0 ? Math.max(0, Math.min(focusedIndex, safeTotal - 1)) : 0;
  const pageIndex = Math.floor(clamped / pageSize);
  const start = pageIndex * pageSize;
  const end = Math.min(safeTotal, start + pageSize);
  return {
    page: pageIndex + 1,
    totalPages,
    start,
    end,
    hasPrev: pageIndex > 0,
    hasNext: pageIndex < totalPages - 1,
  };
}

export interface LanguageSelectorTriggerProps {
  selectedOption: LanguageOption;
  focused: boolean;
  label?: string;
  totalCount?: number;
  accentColor?: number;
  width?: number;
  style?: ViewStyle;
}

export function LanguageSelectorTrigger({
  selectedOption,
  focused,
  label,
  totalCount = LANGUAGE_CATALOG.length,
  accentColor = COLORS.accentPrimary,
  width,
  style,
}: LanguageSelectorTriggerProps): ReactElement {
  return (
    <FocusFrame
      focused={focused}
      borderRadius={RADII.lg}
      style={width !== undefined ? { width } : undefined}
    >
      <View
        style={{
          height: 60,
          paddingHorizontal: 18,
          borderRadius: RADII.lg,
          backgroundColor: focused ? COLORS.elevatedBright : COLORS.elevated,
          flexDirection: 'row',
          alignItems: 'center',
          justifyContent: 'space-between',
          gap: 16,
          ...style,
        }}
      >
        <View style={{ flexDirection: 'row', alignItems: 'center', gap: 12, flexGrow: 1 }}>
          <Icon name="language" size={22} color={accentColor} />
          <Text maxLines={1} style={{ ...TYPOGRAPHY.cardTitle, fontSize: 24, flexGrow: 1 }}>
            {label ? `${label}: ${selectedOption.nativeName}` : selectedOption.nativeName}
          </Text>
        </View>

        <View style={{ flexDirection: 'row', alignItems: 'center', gap: 12 }}>
          <Text maxLines={1} style={{ ...TYPOGRAPHY.meta, color: accentColor, fontWeight: 700 }}>
            {selectedOption.id.toUpperCase()}
          </Text>
          <View
            style={{
              height: 34,
              paddingHorizontal: 12,
              borderRadius: RADII.pill,
              backgroundColor: COLORS.card,
              justifyContent: 'center',
            }}
          >
            <Text maxLines={1} style={{ ...TYPOGRAPHY.meta, fontSize: 20 }}>
              {totalCount}
            </Text>
          </View>
        </View>
      </View>
    </FocusFrame>
  );
}

export interface LanguagePickerGridProps {
  options?: readonly LanguageOption[];
  selectedId: string;
  focusedIndex: number;
  title?: string;
  accentColor?: number;
  accentSoftColor?: number;
  columns?: number;
  rows?: number;
  style?: ViewStyle;
}

export function LanguagePickerGrid({
  options = LANGUAGE_CATALOG,
  selectedId,
  focusedIndex,
  title,
  accentColor = COLORS.accentPrimary,
  accentSoftColor = COLORS.accentPrimarySoft,
  columns = LANGUAGE_PICKER_COLUMNS,
  rows = LANGUAGE_PICKER_ROWS,
  style,
}: LanguagePickerGridProps): ReactElement {
  const win = computeLanguagePickerWindow(options.length, focusedIndex, columns, rows);
  const visibleOptions = options.slice(win.start, win.end);
  const innerCellWidth = LANGUAGE_PICKER_CELL_WIDTH - 8;
  const innerCellHeight = LANGUAGE_PICKER_CELL_HEIGHT - 8;

  const rowSlices: Array<{ rowIndex: number; items: Array<{ option: LanguageOption; globalIndex: number }> }> = [];
  for (let r = 0; r < rows; r += 1) {
    const startIdx = r * columns;
    const slice = visibleOptions.slice(startIdx, startIdx + columns);
    if (slice.length === 0) break;
    rowSlices.push({
      rowIndex: r,
      items: slice.map((option, c) => ({
        option,
        globalIndex: win.start + startIdx + c,
      })),
    });
  }

  return (
    <View style={{ gap: LANGUAGE_PICKER_CELL_GAP, ...style }}>
      <View
        style={{
          flexDirection: 'row',
          alignItems: 'center',
          justifyContent: 'space-between',
          height: 40,
        }}
      >
        <Text maxLines={1} style={{ ...TYPOGRAPHY.cardTitle, fontSize: 24 }}>
          {title ?? `${options.length}`}
        </Text>
        <View style={{ flexDirection: 'row', alignItems: 'center', gap: 14 }}>
          <Icon
            name="chevronUp"
            size={20}
            color={win.hasPrev ? accentColor : COLORS.textDim}
          />
          <Text maxLines={1} style={{ ...TYPOGRAPHY.meta, color: COLORS.textPrimary, fontWeight: 700 }}>
            {win.page}/{win.totalPages}
          </Text>
          <Icon
            name="chevronDown"
            size={20}
            color={win.hasNext ? accentColor : COLORS.textDim}
          />
        </View>
      </View>

      <View style={{ gap: LANGUAGE_PICKER_CELL_GAP }}>
        {rowSlices.map((row) => (
          <View
            key={row.rowIndex}
            style={{
              flexDirection: 'row',
              gap: LANGUAGE_PICKER_CELL_GAP,
            }}
          >
            {row.items.map(({ option, globalIndex }) => {
              const focused = globalIndex === focusedIndex;
              const selected = option.id === selectedId;
              return (
                <FocusFrame
                  key={option.id}
                  focused={focused}
                  borderRadius={RADII.md}
                  style={{ width: LANGUAGE_PICKER_CELL_WIDTH }}
                >
                  <View
                    style={{
                      width: innerCellWidth,
                      height: innerCellHeight,
                      paddingHorizontal: 16,
                      borderRadius: RADII.md,
                      backgroundColor: selected
                        ? accentSoftColor
                        : focused
                          ? COLORS.elevatedBright
                          : COLORS.elevated,
                      flexDirection: 'row',
                      alignItems: 'center',
                      justifyContent: 'space-between',
                      gap: 12,
                    }}
                  >
                    <Text
                      maxLines={1}
                      style={{
                        ...TYPOGRAPHY.cardTitle,
                        fontSize: 24,
                        color: selected ? accentColor : COLORS.textPrimary,
                        flexGrow: 1,
                      }}
                    >
                      {option.nativeName}
                    </Text>
                    <Text
                      maxLines={1}
                      style={{
                        ...TYPOGRAPHY.meta,
                        fontSize: 20,
                        color: selected ? accentColor : COLORS.textMuted,
                      }}
                    >
                      {option.englishName}
                    </Text>
                  </View>
                </FocusFrame>
              );
            })}
          </View>
        ))}
      </View>
    </View>
  );
}

export interface LanguageSelectorProps {
  open: boolean;
  selectedId: string;
  triggerFocused: boolean;
  pickerFocusedIndex: number;
  options?: readonly LanguageOption[];
  label?: string;
  pickerTitle?: string;
  accentColor?: number;
  accentSoftColor?: number;
  triggerWidth?: number;
}

export function LanguageSelector({
  open,
  selectedId,
  triggerFocused,
  pickerFocusedIndex,
  options = LANGUAGE_CATALOG,
  label,
  pickerTitle,
  accentColor = COLORS.accentPrimary,
  accentSoftColor = COLORS.accentPrimarySoft,
  triggerWidth,
}: LanguageSelectorProps): ReactElement {
  const selectedOption =
    options.find((opt) => opt.id === selectedId) ?? options[0];

  if (open) {
    return (
      <LanguagePickerGrid
        options={options}
        selectedId={selectedOption.id}
        focusedIndex={pickerFocusedIndex}
        title={pickerTitle ?? label}
        accentColor={accentColor}
        accentSoftColor={accentSoftColor}
      />
    );
  }

  return (
    <LanguageSelectorTrigger
      selectedOption={selectedOption}
      focused={triggerFocused}
      label={label}
      totalCount={options.length}
      accentColor={accentColor}
      width={triggerWidth}
    />
  );
}
