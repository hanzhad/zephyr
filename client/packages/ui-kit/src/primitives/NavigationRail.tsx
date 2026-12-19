import type { ReactElement, ReactNode } from 'react';
import { Text, View } from '@tvos/reconciler';
import type { ViewStyle } from '@tvos/protocol';
import {
  BrandMark,
  Icon,
  isIconName,
  type BrandMarkName,
  type IconName,
} from '../icons/index.js';
import {
  COLORS,
  FOCUS_TRANSITION_MS,
  RADII,
  TV_HEIGHT,
  TYPOGRAPHY,
} from '../tokens.js';
import { FocusFrame } from './FocusFrame.js';

export const RAIL_COLLAPSED_WIDTH = 80;
export const RAIL_EXPANDED_WIDTH = 260;

export interface NavigationRailItem {
  id: string;
  label: string;
  /** Semantic vector icon name (preferred) */
  iconName?: IconName;
  /** Backwards-compatible icon slot; if it matches an IconName it renders as vector <Icon> */
  icon?: string;
  badge?: string;
}

export interface NavigationRailProps {
  title: string;
  /** Optional vector brand mark rendered at top of rail instead of 2-letter box */
  brandMark?: BrandMarkName;
  items: readonly NavigationRailItem[];
  activeId: string;
  focusedIndex?: number | null;
  collapsed?: boolean;
  /** Render expanded rail as a floating overlay without shifting content grid (CJ-5) */
  overlay?: boolean;
  width?: number;
  accentColor?: number;
  accentSoftColor?: number;
  titleColor?: number;
  footerText?: string;
  renderHeader?: () => ReactNode;
  renderFooter?: () => ReactNode;
  style?: ViewStyle;
}

const FALLBACK_ID_ICON_MAP: Record<string, IconName> = {
  home: 'home',
  channels: 'tv',
  tv: 'tv',
  movies: 'movies',
  series: 'series',
  shows: 'shows',
  continue: 'resume',
  favourites: 'star',
  favorites: 'star',
  search: 'search',
  subscriptions: 'subscriptions',
  watch_later: 'watchLater',
  watchLater: 'watchLater',
  history: 'history',
  playlists: 'playlists',
  trending: 'trending',
  settings: 'settings',
  guide: 'guide',
  archive: 'archive',
};

function resolveRailIcon(item: NavigationRailItem): IconName | null {
  if (item.iconName) return item.iconName;
  if (item.icon && item.icon.trim().length > 0) {
    if (isIconName(item.icon.trim())) {
      return item.icon.trim() as IconName;
    }
    // Pre-Wave-2 legacy caller passed a raw text icon string; preserve until Wave 2 migrates
    return null;
  }
  const byId = FALLBACK_ID_ICON_MAP[item.id] ?? FALLBACK_ID_ICON_MAP[item.id.toLowerCase()];
  if (byId) return byId;
  return 'film';
}

function HamburgerBars({ color }: { color: number }): ReactElement {
  return (
    <View style={{ width: 24, height: 18, justifyContent: 'space-between', alignItems: 'center' }}>
      <View style={{ width: 22, height: 2.5, borderRadius: 2, backgroundColor: color }} />
      <View style={{ width: 22, height: 2.5, borderRadius: 2, backgroundColor: color }} />
      <View style={{ width: 22, height: 2.5, borderRadius: 2, backgroundColor: color }} />
    </View>
  );
}

export function NavigationRail({
  title,
  brandMark,
  items,
  activeId,
  focusedIndex = null,
  collapsed = false,
  overlay = false,
  width,
  accentColor = COLORS.accentIce,
  accentSoftColor = COLORS.accentIceSoft,
  titleColor = COLORS.textPrimary,
  footerText,
  renderHeader,
  renderFooter,
  style,
}: NavigationRailProps): ReactElement {
  const effectiveWidth =
    width ?? (collapsed ? RAIL_COLLAPSED_WIDTH : RAIL_EXPANDED_WIDTH);

  const overlayStyle: ViewStyle = overlay && !collapsed
    ? {
        position: 'absolute',
        top: 0,
        left: 0,
        height: TV_HEIGHT,
        backgroundColor: COLORS.overlay,
        borderRadius: 0,
        paddingHorizontal: 18,
        paddingVertical: 48,
      }
    : {};

  return (
    <View
      style={{
        width: effectiveWidth,
        backgroundColor: collapsed ? COLORS.transparent : COLORS.surface,
        borderRadius: collapsed ? 0 : RADII.xxl,
        padding: collapsed ? 8 : 14,
        gap: 10,
        justifyContent: 'space-between',
        transitionMs: FOCUS_TRANSITION_MS,
        ...overlayStyle,
        ...style,
      }}
    >
      <View style={{ gap: 8 }}>
        {renderHeader ? (
          renderHeader()
        ) : collapsed ? (
          <View
            style={{
              height: 48,
              justifyContent: 'center',
              alignItems: 'center',
            }}
          >
            {brandMark ? (
              <BrandMark name={brandMark} size={36} />
            ) : (
              <HamburgerBars color={titleColor} />
            )}
          </View>
        ) : (
          <View
            style={{
              flexDirection: 'row',
              alignItems: 'center',
              gap: 12,
              paddingHorizontal: 10,
              paddingVertical: 6,
            }}
          >
            {brandMark ? <BrandMark name={brandMark} size={34} /> : null}
            <Text
              maxLines={1}
              style={{
                ...TYPOGRAPHY.sectionTitle,
                fontSize: 26,
                color: titleColor,
                flexGrow: 1,
              }}
            >
              {title}
            </Text>
          </View>
        )}

        {items.map((item, idx) => {
          const focused = focusedIndex === idx;
          const selected = item.id === activeId;
          const iconName = resolveRailIcon(item);
          const iconColor = selected
            ? accentColor
            : focused
              ? COLORS.white
              : COLORS.textMuted;

          if (collapsed) {
            return (
              <FocusFrame
                key={item.id}
                focused={focused}
                borderRadius={RADII.lg}
                padding={3}
              >
                <View
                  style={{
                    height: 52,
                    borderRadius: RADII.lg,
                    backgroundColor: selected
                      ? accentSoftColor
                      : focused
                        ? COLORS.surfaceHover
                        : COLORS.transparent,
                    justifyContent: 'center',
                    alignItems: 'center',
                  }}
                >
                  {iconName ? (
                    <Icon name={iconName} size={24} color={iconColor} />
                  ) : (
                    <Text
                      maxLines={1}
                      style={{
                        ...TYPOGRAPHY.rail,
                        fontSize: 22,
                        color: iconColor,
                        textAlign: 'center',
                      }}
                    >
                      {item.icon ?? ''}
                    </Text>
                  )}
                </View>
              </FocusFrame>
            );
          }

          return (
            <FocusFrame
              key={item.id}
              focused={focused}
              borderRadius={RADII.lg}
            >
              <View
                style={{
                  height: 52,
                  paddingHorizontal: 14,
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
                {iconName ? (
                  <Icon name={iconName} size={22} color={iconColor} />
                ) : item.icon ? (
                  <Text
                    maxLines={1}
                    style={{
                      ...TYPOGRAPHY.rail,
                      fontSize: 22,
                      color: iconColor,
                      width: 26,
                      textAlign: 'center',
                    }}
                  >
                    {item.icon}
                  </Text>
                ) : null}
                <Text
                  maxLines={1}
                  style={{
                    ...TYPOGRAPHY.rail,
                    fontSize: 22,
                    color: selected ? accentColor : COLORS.textPrimary,
                    flexGrow: 1,
                  }}
                >
                  {item.label}
                </Text>
                {item.badge ? (
                  <Text
                    maxLines={1}
                    style={{
                      ...TYPOGRAPHY.meta,
                      fontSize: 17,
                      color: selected ? accentColor : COLORS.textMuted,
                    }}
                  >
                    {item.badge}
                  </Text>
                ) : null}
              </View>
            </FocusFrame>
          );
        })}
      </View>

      {collapsed ? null : renderFooter ? (
        renderFooter()
      ) : footerText ? (
        <View style={{ paddingHorizontal: 10, paddingVertical: 4 }}>
          <Text maxLines={1} style={TYPOGRAPHY.meta}>
            {footerText}
          </Text>
        </View>
      ) : null}
    </View>
  );
}
