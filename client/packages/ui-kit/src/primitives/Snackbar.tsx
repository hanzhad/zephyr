import type { ReactElement } from 'react';
import { Text, View } from '@tvos/reconciler';
import type { ViewStyle } from '@tvos/protocol';
import { Icon, type IconName } from '../icons/index.js';
import { COLORS, RADII, TYPOGRAPHY } from '../tokens.js';

export type SnackbarTone = 'info' | 'success' | 'error';

export interface SnackbarProps {
  message: string;
  tone?: SnackbarTone;
  icon?: IconName;
  actionLabel?: string;
  style?: ViewStyle;
}

function getToneSpec(tone: SnackbarTone): { icon: IconName; color: number } {
  if (tone === 'error') {
    return { icon: 'error', color: COLORS.destructive };
  }
  if (tone === 'success') {
    return { icon: 'check', color: COLORS.green };
  }
  return { icon: 'info', color: COLORS.accentIce };
}

/**
 * Bottom-aligned floating pill notification. Never a full-width top banner.
 */
export function Snackbar({
  message,
  tone = 'info',
  icon,
  actionLabel,
  style,
}: SnackbarProps): ReactElement {
  const spec = getToneSpec(tone);
  const resolvedIcon = icon ?? spec.icon;

  return (
    <View
      style={{
        height: 54,
        paddingHorizontal: 22,
        borderRadius: RADII.pill,
        backgroundColor: COLORS.elevated,
        borderWidth: tone === 'error' ? 1.5 : 0,
        borderColor: tone === 'error' ? COLORS.destructive : COLORS.transparent,
        flexDirection: 'row',
        alignItems: 'center',
        gap: 14,
        ...style,
      }}
    >
      <Icon name={resolvedIcon} size={22} color={spec.color} />
      <Text
        maxLines={1}
        style={{
          ...TYPOGRAPHY.body,
          fontSize: 21,
          fontWeight: 600,
          color: COLORS.textPrimary,
        }}
      >
        {message}
      </Text>
      {actionLabel ? (
        <View
          style={{
            paddingHorizontal: 14,
            height: 34,
            borderRadius: RADII.pill,
            backgroundColor: COLORS.surfaceHover,
            justifyContent: 'center',
          }}
        >
          <Text
            maxLines={1}
            style={{
              ...TYPOGRAPHY.chip,
              fontSize: 18,
              color: spec.color,
            }}
          >
            {actionLabel}
          </Text>
        </View>
      ) : null}
    </View>
  );
}
