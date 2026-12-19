import type { ReactElement, ReactNode } from 'react';
import { Image, Text, View } from '@tvos/reconciler';
import {
  BrandMark,
  Icon,
  type BrandMarkName,
  type IconName,
} from '../icons/index.js';
import { COLORS, RADII, TYPOGRAPHY } from '../tokens.js';
import { FocusFrame } from './FocusFrame.js';

export interface AppTileProps {
  label: string;
  subtitle?: string;
  /** Semantic vector brand emblem (preferred over iconText) */
  brandMark?: BrandMarkName;
  /** Semantic vector icon (alternative to brandMark) */
  iconName?: IconName;
  /** Legacy fallback only — prefer brandMark or iconName */
  iconText?: string;
  iconUri?: string;
  iconNode?: ReactNode;
  badgeColor?: number;
  surfaceColor?: number;
  focused?: boolean;
  /** Option A (CJ-3): show app label ONLY when focused (default true) */
  showLabelOnlyOnFocus?: boolean;
  width?: number;
  height?: number;
  ringColor?: number;
  focusScale?: number;
  ringWidth?: number;
}

export function AppTile({
  label,
  subtitle,
  brandMark,
  iconName,
  iconText,
  iconUri,
  iconNode,
  badgeColor = COLORS.surfaceHover,
  surfaceColor = COLORS.cardGlass,
  focused = false,
  showLabelOnlyOnFocus = true,
  width = 280,
  height = 200,
  ringColor = COLORS.focusRing,
  focusScale = 1.04,
  ringWidth = 3,
}: AppTileProps): ReactElement {
  const showLabel = !showLabelOnlyOnFocus || focused;
  const innerWidth = Math.max(0, width - 8);
  const innerHeight = Math.max(0, height - 8);
  const emblemSize = Math.round(Math.min(innerWidth, innerHeight) * 0.56);

  return (
    <View style={{ width, alignItems: 'center', gap: 14 }}>
      <FocusFrame
        focused={focused}
        borderRadius={RADII.xxl}
        accentColor={ringColor}
        focusScale={focusScale}
        ringWidth={ringWidth}
        style={{ width }}
      >
        <View
          style={{
            width: innerWidth,
            height: innerHeight,
            borderRadius: RADII.xxl,
            backgroundColor: surfaceColor,
            justifyContent: 'center',
            alignItems: 'center',
            overflow: 'hidden',
          }}
        >
          {iconNode ? (
            iconNode
          ) : brandMark ? (
            <BrandMark name={brandMark} size={emblemSize} />
          ) : iconName ? (
            <Icon
              name={iconName}
              size={Math.round(emblemSize * 0.72)}
              color={COLORS.textPrimary}
            />
          ) : iconUri ? (
            <Image
              src={iconUri}
              resizeMode="contain"
              style={{
                width: Math.round(innerWidth * 0.56),
                height: Math.round(innerHeight * 0.56),
              }}
            />
          ) : iconText ? (
            <View
              style={{
                width: 92,
                height: 92,
                borderRadius: RADII.xxl,
                backgroundColor: badgeColor,
                justifyContent: 'center',
                alignItems: 'center',
              }}
            >
              <Text
                maxLines={1}
                style={{
                  ...TYPOGRAPHY.heroTitle,
                  fontSize: 38,
                  color: COLORS.textPrimary,
                  textAlign: 'center',
                }}
              >
                {iconText}
              </Text>
            </View>
          ) : (
            <BrandMark name="media-stick" size={emblemSize} />
          )}
        </View>
      </FocusFrame>

      {showLabel ? (
        <View style={{ alignItems: 'center', gap: 2, width }}>
          <Text
            maxLines={1}
            style={{
              ...TYPOGRAPHY.cardTitle,
              fontSize: 24,
              color: COLORS.textPrimary,
              textAlign: 'center',
            }}
          >
            {label}
          </Text>
          {subtitle ? (
            <Text
              maxLines={1}
              style={{
                ...TYPOGRAPHY.meta,
                fontSize: 18,
                color: COLORS.textMuted,
                textAlign: 'center',
              }}
            >
              {subtitle}
            </Text>
          ) : null}
        </View>
      ) : (
        <View style={{ height: 32 }} />
      )}
    </View>
  );
}
