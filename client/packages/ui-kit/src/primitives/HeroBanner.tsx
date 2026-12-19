import type { ReactElement, ReactNode } from 'react';
import { Image, Text, View } from '@tvos/reconciler';
import type { ViewStyle } from '@tvos/protocol';
import type { IconName } from '../icons/index.js';
import {
  COLORS,
  HERO_SCRIM_BOTTOM_URI,
  HERO_SCRIM_LEFT_URI,
  RADII,
  TYPOGRAPHY,
} from '../tokens.js';
import { Button, type ButtonVariant } from './Button.js';

export interface HeroBannerAction {
  id: string;
  label: string;
  icon?: IconName;
  variant?: ButtonVariant;
  focused?: boolean;
  accentColor?: number;
}

export interface HeroBannerProps {
  title: string;
  subtitle?: string;
  synopsis?: string;
  metaText?: string;
  badgeText?: string;
  badgeActive?: boolean;
  secondaryMeta?: string;
  imageUri?: string;
  width?: number;
  height?: number;
  settling?: boolean;
  /** Full-bleed borderless dissolve into canvas (CJ-6, default true) */
  fullBleed?: boolean;
  accentColor?: number;
  accentSoftColor?: number;
  /** Direct quick-action buttons (Watch / From start / TV Guide) */
  actions?: readonly HeroBannerAction[];
  ctaSlot?: ReactNode;
  style?: ViewStyle;
}

/**
 * Full-bleed cinematic hero spotlight (CJ-6).
 * Renders high-res backdrop artwork dissolving seamlessly into #0B0D11 via
 * multi-stop left-to-right and bottom-to-top SVG gradient scrims, zero 1px border,
 * zero letter-box fallbacks, and suppresses ALL <Image> mounts while settling.
 */
export function HeroBanner({
  title,
  subtitle,
  synopsis,
  metaText,
  badgeText,
  badgeActive = false,
  secondaryMeta,
  imageUri,
  width,
  height = 240,
  settling = false,
  fullBleed = true,
  accentColor = COLORS.accentIce,
  accentSoftColor = COLORS.accentIceSoft,
  actions,
  ctaSlot,
  style,
}: HeroBannerProps): ReactElement {
  const showImage = !settling && Boolean(imageUri);
  const bodyCopy = synopsis ?? subtitle;
  const radius = fullBleed ? RADII.xl : RADII.xl;

  return (
    <View
      style={{
        ...(width !== undefined ? { width } : {}),
        height,
        borderRadius: radius,
        backgroundColor: settling ? COLORS.skeletonBase : COLORS.canvas,
        overflow: 'hidden',
        ...style,
      }}
    >
      {/* Full-bleed edge-to-edge backdrop artwork (suppressed while settling) */}
      {showImage ? (
        <>
          <Image
            src={imageUri!}
            resizeMode="cover"
            style={{
              position: 'absolute',
              top: 0,
              right: 0,
              width: '72%',
              height,
            }}
          />
          {/* Smooth multi-stop left-to-right dissolve scrim */}
          <Image
            src={HERO_SCRIM_LEFT_URI}
            resizeMode="cover"
            style={{
              position: 'absolute',
              top: 0,
              left: 0,
              width: '100%',
              height,
            }}
          />
          {/* Smooth multi-stop bottom-to-top dissolve scrim */}
          <Image
            src={HERO_SCRIM_BOTTOM_URI}
            resizeMode="cover"
            style={{
              position: 'absolute',
              top: 0,
              left: 0,
              width: '100%',
              height,
            }}
          />
        </>
      ) : null}

      {/* Foreground metadata & direct quick-actions */}
      <View
        style={{
          flexGrow: 1,
          height,
          paddingHorizontal: fullBleed ? 20 : 28,
          paddingVertical: 16,
          justifyContent: 'center',
          gap: 8,
        }}
      >
        {badgeText || metaText || secondaryMeta ? (
          <View style={{ flexDirection: 'row', alignItems: 'center', gap: 12, height: 28 }}>
            {badgeText ? (
              <View
                style={{
                  backgroundColor: badgeActive ? COLORS.accentSignal : accentSoftColor,
                  borderRadius: RADII.pill,
                  paddingHorizontal: 12,
                  paddingVertical: 3,
                }}
              >
                <Text
                  maxLines={1}
                  style={{
                    ...TYPOGRAPHY.meta,
                    fontSize: 17,
                    fontWeight: 700,
                    color: badgeActive ? COLORS.white : accentColor,
                  }}
                >
                  {badgeText}
                </Text>
              </View>
            ) : null}
            {metaText ? (
              <Text
                maxLines={1}
                style={{
                  ...TYPOGRAPHY.meta,
                  fontSize: 19,
                  fontWeight: 600,
                  color: COLORS.accentGold,
                }}
              >
                {metaText}
              </Text>
            ) : null}
            {secondaryMeta ? (
              <Text
                maxLines={1}
                style={{
                  ...TYPOGRAPHY.meta,
                  fontSize: 19,
                  color: COLORS.textMuted,
                }}
              >
                {secondaryMeta}
              </Text>
            ) : null}
          </View>
        ) : null}

        <Text
          maxLines={1}
          style={{
            ...TYPOGRAPHY.heroTitle,
            fontSize: height >= 220 ? 40 : 34,
            color: COLORS.textPrimary,
          }}
        >
          {title}
        </Text>

        {bodyCopy ? (
          <Text
            maxLines={2}
            style={{
              ...TYPOGRAPHY.body,
              fontSize: 20,
              color: COLORS.textMuted,
              width: width ? Math.round(width * 0.62) : undefined,
            }}
          >
            {bodyCopy}
          </Text>
        ) : null}

        {actions && actions.length > 0 ? (
          <View style={{ flexDirection: 'row', alignItems: 'center', gap: 12, paddingVertical: 4 }}>
            {actions.map((act) => (
              <Button
                key={act.id}
                label={act.label}
                icon={act.icon}
                variant={act.variant ?? 'secondary'}
                focused={act.focused}
                accentColor={act.accentColor}
                size="sm"
              />
            ))}
          </View>
        ) : ctaSlot ? (
          <View style={{ flexDirection: 'row', alignItems: 'center', gap: 12, paddingVertical: 4 }}>
            {ctaSlot}
          </View>
        ) : null}
      </View>
    </View>
  );
}
