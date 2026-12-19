import type { ReactElement } from 'react';
import { Text, View } from '@tvos/reconciler';
import type { ViewStyle } from '@tvos/protocol';
import { COLORS, RADII, TYPOGRAPHY } from '../tokens.js';
import { FocusFrame } from './FocusFrame.js';

export type StatusDotTone = 'green' | 'amber' | 'muted';

export interface StatusRowCardProps {
  title: string;
  statusText: string;
  tone?: StatusDotTone;
  actionLabel?: string;
  focused?: boolean;
  focusMode?: 'row' | 'action';
  actionSelected?: boolean;
  accentColor?: number;
  width?: number;
  height?: number;
  style?: ViewStyle;
}

function getDotColor(tone: StatusDotTone): number {
  if (tone === 'green') return COLORS.green;
  if (tone === 'amber') return COLORS.amber;
  return COLORS.textDim;
}

export function StatusRowCard({
  title,
  statusText,
  tone = 'muted',
  actionLabel,
  focused = false,
  focusMode = 'row',
  actionSelected = false,
  accentColor = COLORS.accentPrimary,
  width,
  height = 64,
  style,
}: StatusRowCardProps): ReactElement {
  const rowFocused = focusMode === 'row' && focused;
  const actionFocused = focusMode === 'action' && focused;

  const actionPill = actionLabel ? (
    <View
      style={{
        height: 42,
        paddingHorizontal: 18,
        borderRadius: RADII.pill,
        backgroundColor: actionSelected
          ? accentColor
          : rowFocused
            ? COLORS.surfaceHover
            : COLORS.surface,
        justifyContent: 'center',
      }}
    >
      <Text
        maxLines={1}
        style={{
          ...TYPOGRAPHY.chip,
          fontSize: 20,
          color: actionSelected ? COLORS.textDark : COLORS.textPrimary,
        }}
      >
        {actionLabel}
      </Text>
    </View>
  ) : null;

  const rowContent = (
    <View
      style={{
        height,
        paddingHorizontal: 18,
        borderRadius: RADII.lg,
        backgroundColor: rowFocused ? COLORS.elevatedBright : COLORS.elevated,
        flexDirection: 'row',
        alignItems: 'center',
        justifyContent: 'space-between',
        gap: 16,
        ...style,
      }}
    >
      <View style={{ flexDirection: 'row', alignItems: 'center', gap: 14, flexGrow: 1 }}>
        <View
          style={{
            width: 12,
            height: 12,
            borderRadius: 6,
            backgroundColor: getDotColor(tone),
          }}
        />
        <Text maxLines={1} style={{ ...TYPOGRAPHY.cardTitle, fontSize: 24, flexGrow: 1 }}>
          {title}
        </Text>
      </View>

      <View style={{ flexDirection: 'row', alignItems: 'center', gap: 14 }}>
        <Text maxLines={1} style={{ ...TYPOGRAPHY.meta, fontSize: 22 }}>
          {statusText}
        </Text>
        {actionPill ? (
          focusMode === 'action' ? (
            <FocusFrame focused={actionFocused} borderRadius={RADII.md}>
              {actionPill}
            </FocusFrame>
          ) : (
            actionPill
          )
        ) : null}
      </View>
    </View>
  );

  if (focusMode === 'row') {
    return (
      <FocusFrame
        focused={rowFocused}
        borderRadius={RADII.lg}
        style={width !== undefined ? { width } : undefined}
      >
        {rowContent}
      </FocusFrame>
    );
  }

  return (
    <View style={width !== undefined ? { width } : undefined}>
      {rowContent}
    </View>
  );
}
