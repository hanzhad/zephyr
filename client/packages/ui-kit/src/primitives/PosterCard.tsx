import type { ReactElement } from 'react';
import { Image, Text, View } from '@tvos/reconciler';
import { Icon } from '../icons/index.js';
import { COLORS, RADII, TYPOGRAPHY } from '../tokens.js';
import { FocusFrame } from './FocusFrame.js';

export interface PosterCardProps {
  title: string;
  metaText?: string;
  posterUri?: string;
  badgeText?: string;
  isFavourite?: boolean;
  focused?: boolean;
  cardWidth: number;
  cardHeight: number;
  posterWidth: number;
  posterHeight: number;
  ringColor?: number;
}

/**
 * Borderless 2:3 corner-clipped poster directly on canvas (CJ-4).
 * Crisp white focus halo wraps ONLY the poster artwork; title + metadata sit
 * directly on the canvas below with zero grey coffin card wrapper.
 */
export function PosterCard({
  title,
  metaText,
  posterUri,
  badgeText,
  isFavourite = false,
  focused = false,
  cardWidth,
  cardHeight,
  posterWidth,
  posterHeight,
  ringColor = COLORS.focusRing,
}: PosterCardProps): ReactElement {
  return (
    <View
      style={{
        width: cardWidth,
        height: cardHeight,
        flexDirection: 'column',
        gap: 10,
      }}
    >
      <FocusFrame
        focused={focused}
        borderRadius={RADII.xl}
        accentColor={ringColor}
        padding={3}
        ringWidth={3}
        focusScale={1.04}
        style={{ width: posterWidth + 6 }}
      >
        <View
          style={{
            width: posterWidth,
            height: posterHeight,
            borderRadius: RADII.xl,
            backgroundColor: COLORS.surface,
            justifyContent: 'center',
            alignItems: 'center',
            overflow: 'hidden',
          }}
        >
          {posterUri ? (
            <Image
              src={posterUri}
              resizeMode="cover"
              style={{
                width: posterWidth,
                height: posterHeight,
                borderRadius: RADII.xl,
              }}
            />
          ) : (
            <View
              style={{
                width: 68,
                height: 68,
                borderRadius: 34,
                backgroundColor: COLORS.elevated,
                justifyContent: 'center',
                alignItems: 'center',
              }}
            >
              <Icon name="movies" size={34} color={COLORS.textMuted} />
            </View>
          )}

          {badgeText ? (
            <View
              style={{
                position: 'absolute',
                top: 12,
                right: 12,
                backgroundColor: COLORS.overlay,
                borderRadius: RADII.xs,
                paddingHorizontal: 10,
                paddingVertical: 4,
              }}
            >
              <Text
                maxLines={1}
                style={{
                  ...TYPOGRAPHY.meta,
                  fontSize: 17,
                  fontWeight: 700,
                  color: COLORS.accentGold,
                }}
              >
                {badgeText}
              </Text>
            </View>
          ) : null}

          {isFavourite ? (
            <View
              style={{
                position: 'absolute',
                top: 12,
                left: 12,
                width: 32,
                height: 32,
                backgroundColor: COLORS.overlay,
                borderRadius: RADII.xs,
                justifyContent: 'center',
                alignItems: 'center',
              }}
            >
              <Icon name="starFilled" size={18} color={COLORS.accentGold} />
            </View>
          ) : null}
        </View>
      </FocusFrame>

      {/* Borderless typography directly on canvas */}
      <View
        style={{
          width: posterWidth,
          paddingHorizontal: 4,
          gap: 3,
        }}
      >
        <Text
          maxLines={1}
          style={{
            ...TYPOGRAPHY.cardTitle,
            fontSize: 22,
            color: focused ? COLORS.white : COLORS.textPrimary,
          }}
        >
          {title}
        </Text>
        <Text
          maxLines={1}
          style={{
            ...TYPOGRAPHY.meta,
            fontSize: 18,
            color: COLORS.textMuted,
          }}
        >
          {metaText ?? ''}
        </Text>
      </View>
    </View>
  );
}
