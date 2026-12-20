import type { ReactElement } from 'react';
import type { ViewStyle } from '@tvos/protocol';
import {
  getThemePalette,
  RADII,
  SPACING,
  type ThemeMode,
} from '../tokens.js';
import { Icon } from '../icons/index.js';
import { Stack, Surface, Text } from '../atoms/index.js';

export interface StepItem {
  id: string;
  label: string;
  status: 'done' | 'current' | 'todo';
}

export interface StepListProps {
  steps: readonly StepItem[];
  theme?: ThemeMode;
  style?: ViewStyle;
}

/**
 * Zone A1 numbered step progress list for onboarding and setup wizards.
 */
export function StepList({
  steps,
  theme = 'light',
  style,
}: StepListProps): ReactElement {
  const palette = getThemePalette(theme);

  return (
    <Stack direction="column" gap={SPACING.sm} style={style}>
      {steps.map((step, idx) => {
        const isDone = step.status === 'done';
        const isCurrent = step.status === 'current';

        return (
          <Stack key={step.id} direction="row" align="center" gap={SPACING.md}>
            <Surface
              level={isDone || isCurrent ? 'primary' : 'floating'}
              theme={theme}
              radius={RADII.full}
              style={{
                width: 28,
                height: 28,
                alignItems: 'center',
                justifyContent: 'center',
              }}
            >
              {isDone ? (
                <Icon name="check" size={14} color={palette.onPrimary} />
              ) : (
                <Text
                  role="monoMd"
                  tone={isCurrent ? 'onPrimary' : 'secondary'}
                  theme={theme}
                  maxLines={1}
                >
                  {String(idx + 1)}
                </Text>
              )}
            </Surface>
            <Text
              role={isCurrent ? 'labelLg' : 'bodyMd'}
              tone={isCurrent ? 'primary' : 'secondary'}
              theme={theme}
              maxLines={2}
            >
              {step.label}
            </Text>
          </Stack>
        );
      })}
    </Stack>
  );
}
