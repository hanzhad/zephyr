import type { ReactElement } from 'react';
import { Text, View } from '@tvos/reconciler';
import { sanitizeOnboardingInput, t } from '@tvos/protocol';
import { Button, Icon, ModalFrame, QrCode } from '@tvos/ui-kit';
import type { TvShellStore } from '../hooks/useTvShellStore.js';
import { COLORS, RADII, TYPOGRAPHY } from '../theme.js';

export interface OnboardingOverlayProps {
  store: TvShellStore;
}

/**
 * Real scannable QR wrapper backed by @tvos/ui-kit QrCode (ISO/IEC 18004 SVG).
 * Replaces the legacy hardcoded 13x13 fake QR matrix.
 */
export function QrBadge({
  value = 'http://192.168.2.2:8080',
  size = 182,
}: {
  value?: string;
  size?: number;
}): ReactElement {
  return <QrCode value={value} size={size} />;
}

export function OnboardingOverlay({ store }: OnboardingOverlayProps): ReactElement | null {
  const rawDoc = store.activeOnboardingDoc;
  if (!rawDoc) return null;

  const doc = sanitizeOnboardingInput(rawDoc);
  const { locale, focus, system } = store;

  const chipRow = doc.chips?.[0] ?? [];
  const accent = doc.service === 'youtube' ? COLORS.accentSignal : COLORS.accentIce;
  const qrPayload = doc.link || `http://${system.deviceIp}:8080`;

  const buttons = [
    t(locale, 'onboarding.stepNext'),
    t(locale, 'onboarding.renewCode'),
    t(locale, 'common.cancel'),
  ];

  const headerRound =
    doc.round && doc.rounds ? (
      <View
        style={{
          backgroundColor: COLORS.elevated,
          borderRadius: RADII.md,
          paddingHorizontal: 16,
          paddingVertical: 8,
        }}
      >
        <Text maxLines={1} style={TYPOGRAPHY.meta}>
          {doc.round}/{doc.rounds}
        </Text>
      </View>
    ) : undefined;

  return (
    <ModalFrame
      title={doc.title.tv}
      subtitle={doc.kicker?.tv}
      headerActions={headerRound}
      width={1180}
      padding={40}
      gap={24}
    >
      {/* Progress Chips */}
      {chipRow.length > 0 ? (
        <View style={{ flexDirection: 'row', gap: 12 }}>
          {chipRow.map((chip, idx) => (
            <View
              key={idx}
              style={{
                height: 44,
                paddingHorizontal: 18,
                borderRadius: RADII.pill,
                backgroundColor:
                  chip.s === 'done'
                    ? COLORS.green
                    : chip.s === 'now'
                      ? accent
                      : COLORS.elevated,
                justifyContent: 'center',
              }}
            >
              <Text
                maxLines={1}
                style={{
                  ...TYPOGRAPHY.meta,
                  fontWeight: 700,
                  color:
                    chip.s === 'done' || chip.s === 'now'
                      ? COLORS.textDark
                      : COLORS.textMuted,
                }}
              >
                {chip.t}
              </Text>
            </View>
          ))}
        </View>
      ) : null}

      {/* Body: Real scannable QR + Code (signin) or Checklist (keys) */}
      <View style={{ flexDirection: 'row', gap: 36, alignItems: 'center' }}>
        {doc.flow === 'signin' ? (
          <View style={{ alignItems: 'center', gap: 14 }}>
            <QrCode value={qrPayload} size={200} />
            {doc.code ? (
              <View
                style={{
                  backgroundColor: COLORS.elevatedBright,
                  borderRadius: RADII.lg,
                  paddingHorizontal: 24,
                  paddingVertical: 10,
                }}
              >
                <Text maxLines={1} style={{ ...TYPOGRAPHY.heroTitle, color: accent }}>
                  {doc.code}
                </Text>
              </View>
            ) : null}
            {doc.link ? (
              <Text maxLines={1} style={TYPOGRAPHY.meta}>
                {doc.link}
              </Text>
            ) : null}
          </View>
        ) : null}

        <View style={{ flexGrow: 1, gap: 12 }}>
          {doc.steps.map((st, idx) => {
            const active = idx === doc.step;
            const done = idx < doc.step || doc.state === 'done';
            return (
              <View
                key={st.id}
                style={{
                  paddingHorizontal: 18,
                  paddingVertical: 14,
                  borderRadius: RADII.md,
                  backgroundColor: active ? COLORS.elevatedBright : COLORS.elevated,
                  flexDirection: 'row',
                  justifyContent: 'space-between',
                  alignItems: 'center',
                  gap: 12,
                }}
              >
                <Text maxLines={1} style={TYPOGRAPHY.cardTitle}>
                  {st.tv}
                </Text>
                <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8 }}>
                  {done ? <Icon name="check" size={18} color={COLORS.green} /> : null}
                  <Text
                    maxLines={1}
                    style={{
                      ...TYPOGRAPHY.meta,
                      color: done
                        ? COLORS.green
                        : active
                          ? accent
                          : COLORS.textMuted,
                    }}
                  >
                    {done
                      ? t(locale, 'onboarding.statusDone')
                      : active
                        ? t(locale, 'onboarding.statusNow')
                        : t(locale, 'onboarding.statusTodo')}
                  </Text>
                </View>
              </View>
            );
          })}

          {doc.flow === 'keys' && doc.items ? (
            <View style={{ flexDirection: 'row', gap: 10 }}>
              {doc.items.map((item) => (
                <View
                  key={item.id}
                  style={{
                    backgroundColor:
                      item.s === 'ok' ? COLORS.accentIceSoft : COLORS.elevated,
                    borderRadius: RADII.sm,
                    paddingHorizontal: 12,
                    paddingVertical: 6,
                    flexDirection: 'row',
                    alignItems: 'center',
                    gap: 8,
                  }}
                >
                  {item.s === 'ok' ? (
                    <Icon name="check" size={16} color={COLORS.green} />
                  ) : (
                    <View
                      style={{
                        width: 8,
                        height: 8,
                        borderRadius: 4,
                        backgroundColor: COLORS.textMuted,
                      }}
                    />
                  )}
                  <Text
                    maxLines={1}
                    style={{
                      ...TYPOGRAPHY.meta,
                      color: item.s === 'ok' ? COLORS.green : COLORS.textMuted,
                    }}
                  >
                    {item.label}
                  </Text>
                </View>
              ))}
            </View>
          ) : null}
        </View>
      </View>

      {/* Hint & Action Buttons */}
      <View
        style={{
          flexDirection: 'row',
          justifyContent: 'space-between',
          alignItems: 'center',
          gap: 16,
        }}
      >
        <Text maxLines={1} style={TYPOGRAPHY.meta}>
          {doc.hint?.tv ?? t(locale, 'onboarding.secretBlocked')}
        </Text>
        <View style={{ flexDirection: 'row', gap: 14 }}>
          {buttons.map((label, idx) => (
            <Button
              key={label}
              label={label}
              variant={idx === 0 ? 'primary' : 'secondary'}
              accentColor={accent}
              focused={focus.modalIndex === idx}
            />
          ))}
        </View>
      </View>
    </ModalFrame>
  );
}
