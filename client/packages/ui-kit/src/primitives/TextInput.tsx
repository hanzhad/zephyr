import type { ReactElement } from 'react';
import { Text, View } from '@tvos/reconciler';
import type { ViewStyle } from '@tvos/protocol';
import { Icon, type IconName } from '../icons/index.js';
import { COLORS, FOCUS_TRANSITION_MS, RADII, TYPOGRAPHY } from '../tokens.js';

export interface TextInputProps {
  value: string;
  placeholder?: string;
  focused?: boolean;
  disabled?: boolean;
  error?: string;
  leadingIcon?: IconName | null;
  showClear?: boolean;
  width?: number;
  height?: number;
  accentColor?: number;
  style?: ViewStyle;
}

/**
 * High-contrast TV text/search input with explicit >=1.3:1 fill vs canvas
 * and >=3:1 border contrast in idle, focused, and error states.
 */
export function TextInput({
  value,
  placeholder = '',
  focused = false,
  disabled = false,
  error,
  leadingIcon = 'search',
  showClear = true,
  width = 520,
  height = 56,
  accentColor = COLORS.focusRing,
  style,
}: TextInputProps): ReactElement {
  const hasError = Boolean(error && error.trim().length > 0);
  const hasValue = value.length > 0;
  const effectiveFocused = focused && !disabled;

  const borderColor = hasError
    ? COLORS.destructive
    : effectiveFocused
      ? accentColor
      : COLORS.inputBorder;
  const borderWidth = effectiveFocused || hasError ? 2.5 : 1.5;

  return (
    <View style={{ width, gap: 6, opacity: disabled ? 0.45 : 1, ...style }}>
      <View
        style={{
          width,
          height,
          borderRadius: RADII.lg,
          backgroundColor: effectiveFocused ? COLORS.surfaceHover : COLORS.inputBg,
          borderWidth,
          borderColor,
          paddingHorizontal: 18,
          flexDirection: 'row',
          alignItems: 'center',
          justifyContent: 'space-between',
          gap: 12,
          transitionMs: FOCUS_TRANSITION_MS,
        }}
      >
        <View style={{ flexDirection: 'row', alignItems: 'center', gap: 12, flexGrow: 1 }}>
          {leadingIcon ? (
            <Icon
              name={leadingIcon}
              size={22}
              color={
                hasError
                  ? COLORS.destructive
                  : effectiveFocused
                    ? COLORS.textPrimary
                    : COLORS.textMuted
              }
            />
          ) : null}
          <Text
            maxLines={1}
            style={{
              ...TYPOGRAPHY.body,
              fontSize: 22,
              color: hasValue ? COLORS.textPrimary : COLORS.textMuted,
              flexGrow: 1,
            }}
          >
            {hasValue ? value : placeholder}
          </Text>
        </View>

        {showClear && hasValue && !disabled ? (
          <Icon name="close" size={20} color={COLORS.textMuted} />
        ) : null}
      </View>

      {hasError ? (
        <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8, paddingHorizontal: 4 }}>
          <Icon name="error" size={16} color={COLORS.destructive} />
          <Text
            maxLines={1}
            style={{
              ...TYPOGRAPHY.meta,
              fontSize: 18,
              color: COLORS.destructive,
            }}
          >
            {error!}
          </Text>
        </View>
      ) : null}
    </View>
  );
}
