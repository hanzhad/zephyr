import type { ReactElement, ReactNode } from 'react';
import type { ViewStyle } from '@tvos/protocol';
import {
  getThemePalette,
  RADII,
  SPACING,
  type ThemeMode,
} from '../tokens.js';
import { Icon, type IconName } from '../icons/index.js';
import {
  BaseButton,
  Box,
  PopoverSurface,
  Stack,
  Text,
} from '../atoms/index.js';

export interface ModalAction {
  id: string;
  label: string;
  icon?: IconName;
  focused?: boolean;
  disabled?: boolean;
  variant?: 'tonal' | 'secondary' | 'ghost' | 'destructive';
}

export interface GlassModalProps {
  /** Mandatory modal title */
  title: string;
  /** Mandatory context subtitle */
  subtitle: string;
  /** Single Primary CTA slot (enforces <= 1 Primary CTA per modal) */
  primaryAction?: {
    label: string;
    icon?: IconName;
    focused?: boolean;
    disabled?: boolean;
  };
  /** Optional secondary/tonal/ghost/destructive actions */
  secondaryActions?: readonly ModalAction[];
  /** Close button focus state (× close cue is always rendered) */
  closeFocused?: boolean;
  width?: number;
  height?: number;
  align?: 'center' | 'right' | 'left';
  theme?: ThemeMode;
  style?: ViewStyle;
  children?: ReactNode;
}

/**
 * Zone A1 Spatial Frosted-Glass Modal matching DESIGN.md & TvosUIKit.html.
 * Enforces:
 * - Required `title` and `subtitle`
 * - Accessible `×` close button rendered via vector <Icon name="close" />
 * - At most 1 `primary` CTA via dedicated `primaryAction` slot
 */
export function GlassModal({
  title,
  subtitle,
  primaryAction,
  secondaryActions,
  closeFocused = false,
  width = 760,
  height,
  align = 'center',
  theme = 'light',
  style,
  children,
}: GlassModalProps): ReactElement {
  const palette = getThemePalette(theme);

  return (
    <PopoverSurface
      theme={theme}
      width={width}
      height={height}
      align={align}
      radius={RADII.xl}
      padding={SPACING.xl}
      style={style}
    >
      <Stack direction="row" align="flex-start" justify="space-between" gap={SPACING.md}>
        <Stack direction="column" gap={SPACING.xs} flexGrow={1} flexShrink={1}>
          <Text role="headlineMd" tone="primary" theme={theme} maxLines={1}>
            {title}
          </Text>
          <Text role="bodyMd" tone="secondary" theme={theme} maxLines={2}>
            {subtitle}
          </Text>
        </Stack>

        <BaseButton
          variant="icon"
          focused={closeFocused}
          theme={theme}
          height={40}
          width={40}
          leading={
            <Icon
              name="close"
              size={18}
              color={closeFocused ? palette.primary : palette.onSurface}
            />
          }
        />
      </Stack>

      {children ? <Box flexGrow={1}>{children}</Box> : null}

      {primaryAction || (secondaryActions && secondaryActions.length > 0) ? (
        <Stack direction="row" align="center" gap={SPACING.sm}>
          {primaryAction ? (
            <BaseButton
              label={primaryAction.label}
              variant="primary"
              focused={primaryAction.focused}
              disabled={primaryAction.disabled}
              theme={theme}
              leading={
                primaryAction.icon ? (
                  <Icon
                    name={primaryAction.icon}
                    size={18}
                    color={
                      primaryAction.focused ? palette.onPrimary : palette.onSurface
                    }
                  />
                ) : undefined
              }
            />
          ) : null}

          {secondaryActions?.map((action) => (
            <BaseButton
              key={action.id}
              label={action.label}
              variant={action.variant ?? 'tonal'}
              focused={action.focused}
              disabled={action.disabled}
              theme={theme}
              leading={
                action.icon ? (
                  <Icon
                    name={action.icon}
                    size={18}
                    color={action.focused ? palette.primary : palette.onSurface}
                  />
                ) : undefined
              }
            />
          ))}
        </Stack>
      ) : null}
    </PopoverSurface>
  );
}
