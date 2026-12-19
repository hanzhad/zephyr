import type { ReactElement, ReactNode } from 'react';
import { Text, View } from '@tvos/reconciler';
import type { ViewStyle } from '@tvos/protocol';
import { Icon } from '../icons/index.js';
import {
  COLORS,
  RADII,
  SAFE_CONTENT_HEIGHT,
  SAFE_CONTENT_WIDTH,
  SPACING,
  TV_HEIGHT,
  TV_WIDTH,
  TYPOGRAPHY,
} from '../tokens.js';
import { FocusFrame } from './FocusFrame.js';

export type ModalVariant = 'modal' | 'sheet';

export interface ModalFrameProps {
  title: string;
  subtitle?: string;
  headerActions?: ReactNode;
  variant?: ModalVariant;
  showCloseIcon?: boolean;
  closeFocused?: boolean;
  width?: number;
  height?: number;
  padding?: number;
  gap?: number;
  backdropColor?: number;
  surfaceColor?: number;
  titleColor?: number;
  style?: ViewStyle;
  children?: ReactNode;
}

export function ModalFrame({
  title,
  subtitle,
  headerActions,
  variant = 'modal',
  showCloseIcon = false,
  closeFocused = false,
  width = 1180,
  height,
  padding = SPACING.modalPadding,
  gap = 20,
  backdropColor = COLORS.modalBackdrop,
  surfaceColor = COLORS.card,
  titleColor = COLORS.textPrimary,
  style,
  children,
}: ModalFrameProps): ReactElement {
  const clampedWidth = Math.min(width, SAFE_CONTENT_WIDTH);
  const clampedHeight =
    height !== undefined ? Math.min(height, SAFE_CONTENT_HEIGHT) : undefined;
  const isSheet = variant === 'sheet';

  return (
    <View
      style={{
        position: 'absolute',
        top: 0,
        left: 0,
        width: TV_WIDTH,
        height: TV_HEIGHT,
        backgroundColor: backdropColor,
        justifyContent: isSheet ? 'flex-end' : 'center',
        alignItems: 'center',
        paddingVertical: isSheet ? 48 : 0,
      }}
    >
      <View
        style={{
          width: clampedWidth,
          ...(clampedHeight !== undefined ? { height: clampedHeight } : {}),
          backgroundColor: surfaceColor,
          borderRadius: RADII.modal,
          padding,
          gap,
          ...style,
        }}
      >
        <View
          style={{
            flexDirection: 'row',
            alignItems: 'center',
            justifyContent: 'space-between',
            gap: 16,
          }}
        >
          <View style={{ gap: 4, flexGrow: 1 }}>
            <Text maxLines={1} style={{ ...TYPOGRAPHY.heroTitle, color: titleColor }}>
              {title}
            </Text>
            {subtitle ? (
              <Text maxLines={1} style={TYPOGRAPHY.meta}>
                {subtitle}
              </Text>
            ) : null}
          </View>
          {headerActions || showCloseIcon ? (
            <View style={{ flexDirection: 'row', alignItems: 'center', gap: 12 }}>
              {headerActions}
              {showCloseIcon ? (
                <FocusFrame focused={closeFocused} borderRadius={RADII.pill} padding={3}>
                  <View
                    style={{
                      width: 44,
                      height: 44,
                      borderRadius: 22,
                      backgroundColor: closeFocused ? COLORS.elevatedBright : COLORS.elevated,
                      justifyContent: 'center',
                      alignItems: 'center',
                    }}
                  >
                    <Icon name="close" size={20} color={COLORS.textPrimary} />
                  </View>
                </FocusFrame>
              ) : null}
            </View>
          ) : null}
        </View>
        {children}
      </View>
    </View>
  );
}
