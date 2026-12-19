import type { ReactElement, ReactNode } from 'react';
import { Text, View } from '@tvos/reconciler';
import { Icon, type IconName } from '../icons/index.js';
import {
  COLORS,
  RADII,
  SAFE_CONTENT_HEIGHT,
  SAFE_CONTENT_WIDTH,
  TYPOGRAPHY,
} from '../tokens.js';
import { FocusFrame } from './FocusFrame.js';

export interface SettingsCategoryItem {
  id: string;
  label: string;
  iconName?: IconName;
  valueSummary?: string;
}

export interface SettingsDetailOption {
  id: string;
  label: string;
  subtitle?: string;
  selected?: boolean;
  tone?: 'default' | 'green' | 'amber' | 'muted';
}

export interface SettingsSplitListProps {
  title: string;
  subtitle?: string;
  categories: readonly SettingsCategoryItem[];
  activeCategoryId: string;
  focusedCategoryIndex?: number | null;
  detailTitle?: string;
  detailSubtitle?: string;
  options?: readonly SettingsDetailOption[];
  focusedOptionIndex?: number | null;
  maxVisibleOptions?: number;
  leftWidth?: number;
  width?: number;
  height?: number;
  accentColor?: number;
  accentSoftColor?: number;
  renderDetail?: () => ReactNode;
  renderFooter?: () => ReactNode;
}

export function computeVerticalListWindow(
  total: number,
  focusedIndex: number,
  maxVisible: number
): { start: number; end: number; hasAbove: boolean; hasBelow: boolean } {
  const safeTotal = Math.max(0, total);
  const safeMax = Math.max(1, maxVisible);
  if (safeTotal <= safeMax) {
    return { start: 0, end: safeTotal, hasAbove: false, hasBelow: false };
  }
  const clamped = Math.max(0, Math.min(focusedIndex, safeTotal - 1));
  const half = Math.floor(safeMax / 2);
  let start = Math.max(0, clamped - half);
  if (start + safeMax > safeTotal) {
    start = safeTotal - safeMax;
  }
  const end = Math.min(safeTotal, start + safeMax);
  return {
    start,
    end,
    hasAbove: start > 0,
    hasBelow: end < safeTotal,
  };
}

const CATEGORY_ICON_FALLBACK: Record<string, IconName> = {
  network: 'wifi',
  display: 'tv',
  audio: 'volumeUp',
  language: 'language',
  lang: 'language',
  accounts: 'accounts',
  power: 'power',
  cec: 'power',
  system: 'settings',
};

function resolveCategoryIcon(cat: SettingsCategoryItem): IconName {
  if (cat.iconName) return cat.iconName;
  return CATEGORY_ICON_FALLBACK[cat.id.toLowerCase()] ?? 'settings';
}

/**
 * Option C 2-column borderless grouped drill-down Settings (CJ-8).
 * Left column: `Icon · Label · Value >` with muted ice-blue #A8C7FA active pill.
 * Right column: single-category detail pane (never dumps all sections at once),
 * with vector checkmarks and vector scroll chevrons (zero Unicode hacks).
 */
export function SettingsSplitList({
  title,
  subtitle,
  categories,
  activeCategoryId,
  focusedCategoryIndex = null,
  detailTitle,
  detailSubtitle,
  options = [],
  focusedOptionIndex = null,
  maxVisibleOptions = 8,
  leftWidth = 440,
  width = 1360,
  height = 840,
  accentColor = COLORS.accentIce,
  accentSoftColor = COLORS.accentIceSoft,
  renderDetail,
  renderFooter,
}: SettingsSplitListProps): ReactElement {
  const clampedWidth = Math.min(width, SAFE_CONTENT_WIDTH);
  const clampedHeight = Math.min(height, SAFE_CONTENT_HEIGHT);
  const activeOptionIdx =
    focusedOptionIndex !== null
      ? focusedOptionIndex
      : Math.max(
          0,
          options.findIndex((o) => o.selected)
        );
  const win = computeVerticalListWindow(
    options.length,
    activeOptionIdx,
    maxVisibleOptions
  );
  const visibleOptions = options.slice(win.start, win.end);

  return (
    <View
      style={{
        width: clampedWidth,
        height: clampedHeight,
        backgroundColor: COLORS.canvasAlt,
        borderRadius: RADII.modal,
        padding: 32,
        gap: 20,
      }}
    >
      {/* Header */}
      <View style={{ gap: 4 }}>
        <Text maxLines={1} style={TYPOGRAPHY.heroTitle}>
          {title}
        </Text>
        {subtitle ? (
          <Text maxLines={1} style={TYPOGRAPHY.meta}>
            {subtitle}
          </Text>
        ) : null}
      </View>

      {/* 2-Column Borderless Split Body */}
      <View style={{ flexDirection: 'row', gap: 28, flexGrow: 1 }}>
        {/* Left Category Rail: Icon · Label · Value > */}
        <View style={{ width: leftWidth, gap: 8 }}>
          {categories.map((cat, idx) => {
            const focused = focusedCategoryIndex === idx;
            const active = cat.id === activeCategoryId;
            const fgPrimary = active ? COLORS.textDark : COLORS.textPrimary;
            const fgMuted = active ? COLORS.textDark : COLORS.textMuted;
            const catIcon = resolveCategoryIcon(cat);

            return (
              <FocusFrame
                key={cat.id}
                focused={focused}
                borderRadius={RADII.lg}
              >
                <View
                  style={{
                    height: 60,
                    paddingHorizontal: 18,
                    borderRadius: RADII.lg,
                    backgroundColor: active
                      ? accentColor
                      : focused
                        ? COLORS.surfaceHover
                        : COLORS.transparent,
                    flexDirection: 'row',
                    alignItems: 'center',
                    justifyContent: 'space-between',
                    gap: 12,
                  }}
                >
                  <View
                    style={{
                      flexDirection: 'row',
                      alignItems: 'center',
                      gap: 14,
                      flexGrow: 1,
                    }}
                  >
                    <Icon name={catIcon} size={22} color={fgPrimary} />
                    <Text
                      maxLines={1}
                      style={{
                        ...TYPOGRAPHY.cardTitle,
                        fontSize: 22,
                        color: fgPrimary,
                        flexGrow: 1,
                      }}
                    >
                      {cat.label}
                    </Text>
                  </View>

                  <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8 }}>
                    {cat.valueSummary ? (
                      <Text
                        maxLines={1}
                        style={{
                          ...TYPOGRAPHY.meta,
                          fontSize: 18,
                          color: fgMuted,
                        }}
                      >
                        {cat.valueSummary}
                      </Text>
                    ) : null}
                    <Icon name="chevronRight" size={18} color={fgMuted} />
                  </View>
                </View>
              </FocusFrame>
            );
          })}
        </View>

        {/* Right Focused Single-Category Detail Pane */}
        <View
          style={{
            flexGrow: 1,
            backgroundColor: COLORS.surface,
            borderRadius: RADII.xxl,
            padding: 24,
            gap: 14,
            overflow: 'hidden',
          }}
        >
          {renderDetail ? (
            renderDetail()
          ) : (
            <>
              {detailTitle || detailSubtitle ? (
                <View style={{ gap: 4 }}>
                  {detailTitle ? (
                    <Text maxLines={1} style={TYPOGRAPHY.sectionTitle}>
                      {detailTitle}
                    </Text>
                  ) : null}
                  {detailSubtitle ? (
                    <Text maxLines={1} style={TYPOGRAPHY.meta}>
                      {detailSubtitle}
                    </Text>
                  ) : null}
                </View>
              ) : null}

              <View style={{ gap: 8, flexGrow: 1 }}>
                {win.hasAbove ? (
                  <View style={{ alignItems: 'center', height: 22, justifyContent: 'center' }}>
                    <Icon name="chevronUp" size={18} color={COLORS.textMuted} />
                  </View>
                ) : null}

                {visibleOptions.map((opt, offset) => {
                  const globalIdx = win.start + offset;
                  const focused = focusedOptionIndex === globalIdx;
                  const selected = Boolean(opt.selected);
                  return (
                    <FocusFrame
                      key={opt.id}
                      focused={focused}
                      borderRadius={RADII.lg}
                    >
                      <View
                        style={{
                          height: 54,
                          paddingHorizontal: 18,
                          borderRadius: RADII.lg,
                          backgroundColor: selected
                            ? accentSoftColor
                            : focused
                              ? COLORS.surfaceHover
                              : COLORS.transparent,
                          flexDirection: 'row',
                          alignItems: 'center',
                          justifyContent: 'space-between',
                          gap: 12,
                        }}
                      >
                        <View
                          style={{
                            flexDirection: 'row',
                            alignItems: 'center',
                            gap: 12,
                            flexGrow: 1,
                          }}
                        >
                          <Text
                            maxLines={1}
                            style={{
                              ...TYPOGRAPHY.cardTitle,
                              fontSize: 22,
                              color: selected ? accentColor : COLORS.textPrimary,
                            }}
                          >
                            {opt.label}
                          </Text>
                          {opt.subtitle ? (
                            <Text
                              maxLines={1}
                              style={{ ...TYPOGRAPHY.meta, fontSize: 18 }}
                            >
                              {opt.subtitle}
                            </Text>
                          ) : null}
                        </View>
                        {selected ? (
                          <Icon name="check" size={22} color={accentColor} />
                        ) : null}
                      </View>
                    </FocusFrame>
                  );
                })}

                {win.hasBelow ? (
                  <View style={{ alignItems: 'center', height: 22, justifyContent: 'center' }}>
                    <Icon name="chevronDown" size={18} color={COLORS.textMuted} />
                  </View>
                ) : null}
              </View>
            </>
          )}
        </View>
      </View>

      {renderFooter ? renderFooter() : null}
    </View>
  );
}
