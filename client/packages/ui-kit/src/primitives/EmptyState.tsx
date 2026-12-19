import type { ReactElement } from 'react';
import { Text, View } from '@tvos/reconciler';
import type { ViewStyle } from '@tvos/protocol';
import { Icon, type IconName } from '../icons/index.js';
import { COLORS, TYPOGRAPHY } from '../tokens.js';
import { Button, type ButtonVariant } from './Button.js';

export interface EmptyStateProps {
  icon?: IconName;
  title: string;
  subtitle?: string;
  ctaLabel?: string;
  ctaIcon?: IconName;
  ctaFocused?: boolean;
  ctaVariant?: ButtonVariant;
  accentColor?: number;
  style?: ViewStyle;
}

/**
 * Borderless centered empty state directly on canvas (no grey box wrapper).
 * Render strictly when !loading && !settling && count === 0.
 */
export function EmptyState({
  icon = 'film',
  title,
  subtitle,
  ctaLabel,
  ctaIcon,
  ctaFocused = false,
  ctaVariant = 'primary',
  accentColor = COLORS.white,
  style,
}: EmptyStateProps): ReactElement {
  return (
    <View
      style={{
        flexGrow: 1,
        paddingHorizontal: 40,
        paddingVertical: 32,
        justifyContent: 'center',
        alignItems: 'center',
        gap: 16,
        ...style,
      }}
    >
      <View
        style={{
          width: 72,
          height: 72,
          borderRadius: 36,
          backgroundColor: COLORS.surface,
          justifyContent: 'center',
          alignItems: 'center',
        }}
      >
        <Icon name={icon} size={34} color={COLORS.textMuted} />
      </View>

      <Text
        maxLines={1}
        style={{
          ...TYPOGRAPHY.sectionTitle,
          fontSize: 30,
          color: COLORS.textPrimary,
          textAlign: 'center',
        }}
      >
        {title}
      </Text>

      {subtitle ? (
        <Text
          maxLines={2}
          style={{
            ...TYPOGRAPHY.body,
            fontSize: 21,
            color: COLORS.textMuted,
            textAlign: 'center',
          }}
        >
          {subtitle}
        </Text>
      ) : null}

      {ctaLabel ? (
        <View style={{ paddingVertical: 6 }}>
          <Button
            label={ctaLabel}
            icon={ctaIcon}
            variant={ctaVariant}
            focused={ctaFocused}
            accentColor={accentColor}
            size="md"
          />
        </View>
      ) : null}
    </View>
  );
}
