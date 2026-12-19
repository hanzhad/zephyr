import type { ReactElement } from 'react';
import { Image, Text, View } from '@tvos/reconciler';
import { Icon } from '../icons/index.js';
import { COLORS, RADII, TYPOGRAPHY } from '../tokens.js';
import { FocusFrame } from './FocusFrame.js';

export interface VideoCardProps {
  title: string;
  creator?: string;
  thumbnailUri?: string;
  badgeText?: string;
  isLiveBadge?: boolean;
  focused?: boolean;
  cardWidth: number;
  cardHeight: number;
  thumbWidth: number;
  thumbHeight: number;
  accentColor?: number;
  ringColor?: number;
}

/**
 * Borderless 16:9 corner-clipped video card directly on canvas.
 * Focus halo wraps ONLY the 16:9 thumbnail; title + creator sit cleanly below.
 */
export function VideoCard({
  title,
  creator,
  thumbnailUri,
  badgeText,
  isLiveBadge = false,
  focused = false,
  cardWidth,
  cardHeight,
  thumbWidth,
  thumbHeight,
  accentColor = COLORS.accentSignal,
  ringColor = COLORS.focusRing,
}: VideoCardProps): ReactElement {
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
        style={{ width: thumbWidth + 6 }}
      >
        <View
          style={{
            width: thumbWidth,
            height: thumbHeight,
            borderRadius: RADII.xl,
            backgroundColor: COLORS.surface,
            justifyContent: 'center',
            alignItems: 'center',
            overflow: 'hidden',
          }}
        >
          {thumbnailUri ? (
            <Image
              src={thumbnailUri}
              resizeMode="cover"
              style={{
                width: thumbWidth,
                height: thumbHeight,
                borderRadius: RADII.xl,
              }}
            />
          ) : (
            <View
              style={{
                width: 60,
                height: 60,
                borderRadius: 30,
                backgroundColor: COLORS.elevated,
                justifyContent: 'center',
                alignItems: 'center',
              }}
            >
              <Icon name="play" size={28} color={COLORS.textMuted} />
            </View>
          )}

          {badgeText ? (
            <View
              style={{
                position: 'absolute',
                bottom: 10,
                right: 10,
                backgroundColor: isLiveBadge ? accentColor : COLORS.overlay,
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
                  color: COLORS.white,
                }}
              >
                {badgeText}
              </Text>
            </View>
          ) : null}
        </View>
      </FocusFrame>

      {/* Borderless title & creator directly on canvas */}
      <View
        style={{
          width: thumbWidth,
          paddingHorizontal: 4,
          gap: 4,
          flexGrow: 1,
        }}
      >
        <Text
          maxLines={2}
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
          {creator ?? ''}
        </Text>
      </View>
    </View>
  );
}
